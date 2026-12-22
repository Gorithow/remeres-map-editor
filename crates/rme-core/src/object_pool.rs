//! Port of `object_pool.{h,cpp}`: the small-object pool behind the
//! class-specific `operator new` of `Item`, `Tile` and `Floor`.
//!
//! The original carves 4 MiB slabs into fixed size classes, keeps a
//! lock-free local freelist for one bound owner thread (the GUI thread,
//! bound in `GUI::LoadMap`), a mutex-guarded remote freelist for frees
//! from other threads, and falls back to the heap for oversized payloads
//! or allocations from a non-owner thread. Every block carries an
//! `AllocationHeader` (magic `RMEP`, class index) immediately before the
//! payload.
//!
//! This workspace forbids `unsafe`, and Rust model objects are `Box`ed /
//! stored by value rather than placement-allocated, so the pool is ported
//! as a safe headless model: blocks are owned byte buffers with the same
//! header layout, size classes, freelist (LIFO) order, owner/remote
//! semantics, fallback rules and statistics. It does not back `Item` /
//! `Tile` / `Floor` allocation. Differences from the original, all
//! deliberate:
//!
//! - Statistics are always tracked on a pool instance; the original only
//!   counts under the compile-time `RME_OBJECT_POOL_STATS` flag (off by
//!   default), so the process-global `reset`/`dump` functions are no-ops
//!   exactly like the default build. Instance snapshots are available via
//!   [`SmallObjectPool::stats`].
//! - An invalid magic/class on deallocate returns an outcome (and drops
//!   the block) instead of the original's `assert(false)` + leak, so the
//!   rejection is observable and testable in every build profile.
//! - Slabs are accounted, not pre-allocated: block storage materialises
//!   on first use and is retained on the freelist afterwards, so payload
//!   bytes survive a free/realloc cycle like the original (only the
//!   header area is overwritten, by the freelist link there, by the new
//!   header here).
//! - [`SmallObjectPool::with_limits`] is a test seam for the slab size /
//!   minimum blocks; [`SmallObjectPool::new`] uses the original values.
//! - Alignment is fixed at 16 (`alignof(std::max_align_t)` on the
//!   Linux/macOS targets); a target where it is 8 (MSVC) would shift
//!   the header size and class thresholds in the original.
//! - `dump_stats` writes to stderr only; the original's stats build
//!   also mirrors each line to `OutputDebugStringA` on Windows.

use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread::ThreadId;

/// `alignof(std::max_align_t)` on the supported targets.
pub const ALIGNMENT: usize = 16;

/// `sizeof(AllocationHeader)`: `alignas(max_align_t)` pads the 8 bytes of
/// fields to a full alignment unit; the payload starts right after it.
pub const HEADER_SIZE: usize = ALIGNMENT;

/// `kMagic`: "RMEP".
pub const MAGIC: u32 = 0x524D_4550;

/// `kFallbackClass`.
pub const FALLBACK_CLASS: u16 = 0xFFFF;

/// `kClassSizes`: total block sizes including the header. They cover the
/// `Item` subclasses, `Tile` and `Floor`.
pub const CLASS_SIZES: [usize; 16] = [
    32, 48, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 512, 768, 1024,
];

/// `kClassCount`.
pub const CLASS_COUNT: usize = CLASS_SIZES.len();

/// `kMaxClassSize`.
pub const MAX_CLASS_SIZE: usize = 1024;

/// `kSlabBytes`.
pub const SLAB_BYTES: usize = 4 * 1024 * 1024;

/// `kMinBlocksPerSlab`.
pub const MIN_BLOCKS_PER_SLAB: usize = 64;

/// Whether the process-global statistics functions do anything. Mirrors
/// the original's default build (`RME_OBJECT_POOL_STATS` undefined = 0).
pub const STATS_ENABLED: bool = false;

/// `alignUp`.
pub const fn align_up(value: usize, alignment: usize) -> usize {
    value.saturating_add(alignment - 1) & !(alignment - 1)
}

const LOOKUP_COUNT: usize = MAX_CLASS_SIZE / ALIGNMENT + 1;

/// `makeClassLookup`: for each alignment unit up to the largest class,
/// the first class that fits it (or the fallback marker).
pub const fn class_lookup() -> [u16; LOOKUP_COUNT] {
    let mut lookup = [FALLBACK_CLASS; LOOKUP_COUNT];
    let mut unit = 0;
    while unit < LOOKUP_COUNT {
        let bytes = unit * ALIGNMENT;
        let mut i = 0;
        while i < CLASS_COUNT {
            if bytes <= CLASS_SIZES[i] {
                lookup[unit] = i as u16;
                break;
            }
            i += 1;
        }
        unit += 1;
    }
    lookup
}

/// `classForPayloadSize`. A zero payload still gets a byte, as in the
/// original (`max(payloadSize, 1)`).
pub fn class_for_payload_size(payload_size: usize) -> u16 {
    let total_size = align_up(HEADER_SIZE.saturating_add(payload_size.max(1)), ALIGNMENT);
    if total_size > MAX_CLASS_SIZE {
        return FALLBACK_CLASS;
    }
    class_lookup()[total_size / ALIGNMENT]
}

/// Blocks carved from one slab of `class` under the original limits:
/// `max(kMinBlocksPerSlab, kSlabBytes / blockSize)`.
pub fn blocks_per_slab(class: usize) -> usize {
    MIN_BLOCKS_PER_SLAB.max(SLAB_BYTES / CLASS_SIZES[class])
}

/// `AllocationHeader`, stored at the start of every block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllocationHeader {
    pub magic: u32,
    pub class_index: u16,
    pub reserved: u16,
}

impl AllocationHeader {
    fn write_into(self, bytes: &mut [u8]) {
        bytes[0..4].copy_from_slice(&self.magic.to_ne_bytes());
        bytes[4..6].copy_from_slice(&self.class_index.to_ne_bytes());
        bytes[6..8].copy_from_slice(&self.reserved.to_ne_bytes());
    }

    fn read_from(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < HEADER_SIZE {
            return None;
        }
        Some(Self {
            magic: u32::from_ne_bytes(bytes[0..4].try_into().ok()?),
            class_index: u16::from_ne_bytes(bytes[4..6].try_into().ok()?),
            reserved: u16::from_ne_bytes(bytes[6..8].try_into().ok()?),
        })
    }
}

/// One allocated block: header followed by payload capacity. The safe
/// stand-in for the `void*` the original returns (payload pointer =
/// header + 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PooledAllocation {
    bytes: Vec<u8>,
    /// `(slab sequence, block index within the slab)` for pooled blocks,
    /// `None` for heap-fallback blocks. Identity only; the original's
    /// equivalent is the block address.
    origin: Option<(u64, usize)>,
}

impl PooledAllocation {
    /// Model a raw block handed to `deallocatePooledObject` (e.g. a
    /// corrupted or foreign pointer in the original).
    pub fn from_block_bytes(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            origin: None,
        }
    }

    pub fn header(&self) -> Option<AllocationHeader> {
        AllocationHeader::read_from(&self.bytes)
    }

    /// Total block size including the header.
    pub fn block_size(&self) -> usize {
        self.bytes.len()
    }

    /// Usable payload bytes after the header.
    pub fn payload_capacity(&self) -> usize {
        self.bytes.len().saturating_sub(HEADER_SIZE)
    }

    pub fn payload(&self) -> &[u8] {
        if self.bytes.len() <= HEADER_SIZE {
            &[]
        } else {
            &self.bytes[HEADER_SIZE..]
        }
    }

    pub fn payload_mut(&mut self) -> &mut [u8] {
        if self.bytes.len() <= HEADER_SIZE {
            &mut []
        } else {
            &mut self.bytes[HEADER_SIZE..]
        }
    }

    /// The whole block including the header. Writing here models the
    /// original's unchecked pointer arithmetic (and corrupting the
    /// header, which deallocate then rejects).
    pub fn block_bytes_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }

    pub fn origin(&self) -> Option<(u64, usize)> {
        self.origin
    }

    pub fn is_fallback(&self) -> bool {
        self.header()
            .is_some_and(|header| header.class_index == FALLBACK_CLASS)
    }
}

/// What a deallocate did, mirroring the original's branches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeallocateOutcome {
    /// Null pointer: no-op.
    Null,
    /// Returned to the owner thread's local freelist.
    PooledLocal,
    /// Freed from a non-owner thread: parked on the remote freelist
    /// until the owner's local list for the class runs dry.
    PooledRemote,
    /// Heap-fallback block, freed immediately.
    Fallback,
    /// Header magic mismatch: original asserts and leaks the block.
    InvalidMagic,
    /// Class index out of range: original asserts and leaks the block.
    InvalidClass,
}

/// `PoolStats`. Counted always here; see the module docs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PoolStats {
    pub alloc_calls: u64,
    pub pooled_alloc_calls: u64,
    pub fallback_size_alloc_calls: u64,
    pub fallback_thread_alloc_calls: u64,
    pub fallback_free_calls: u64,
    pub remote_free_calls: u64,
    pub remote_drain_calls: u64,
    pub slab_refill_calls: u64,
    pub max_fallback_payload_size: u64,
    pub alloc_by_class: [u64; CLASS_COUNT],
    pub refill_by_class: [u64; CLASS_COUNT],
}

impl PoolStats {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The exact lines `PoolStats::dump` emits: one summary line, then
    /// one per class that saw an allocation or a refill.
    pub fn dump_lines(&self) -> Vec<String> {
        let mut lines = vec![format!(
            "[object_pool] alloc={} pooled={} fallback_size={} fallback_thread={} fallback_free={} remote_free={} remote_drain={} slab_refill={} max_fallback_payload={}",
            self.alloc_calls,
            self.pooled_alloc_calls,
            self.fallback_size_alloc_calls,
            self.fallback_thread_alloc_calls,
            self.fallback_free_calls,
            self.remote_free_calls,
            self.remote_drain_calls,
            self.slab_refill_calls,
            self.max_fallback_payload_size,
        )];
        for (i, block_size) in CLASS_SIZES.iter().enumerate() {
            let alloc = self.alloc_by_class[i];
            let refill = self.refill_by_class[i];
            if alloc == 0 && refill == 0 {
                continue;
            }
            lines.push(format!(
                "[object_pool] class={i} block_size={block_size} alloc={alloc} refill={refill}"
            ));
        }
        lines
    }
}

struct Inner {
    owner: Option<ThreadId>,
    local: [Vec<PooledAllocation>; CLASS_COUNT],
    remote: [Vec<PooledAllocation>; CLASS_COUNT],
    slabs: u64,
    slab_bytes_retained: usize,
    stats: PoolStats,
}

/// `SmallObjectPool`. The original's local freelist is lock-free because
/// only the owner thread touches it; here one mutex guards the model
/// state, which preserves every observable ordering (LIFO local/remote,
/// drain-only-when-local-empty, owner claiming rules).
pub struct SmallObjectPool {
    slab_bytes: usize,
    min_blocks_per_slab: usize,
    inner: Mutex<Inner>,
}

impl Default for SmallObjectPool {
    fn default() -> Self {
        Self::new()
    }
}

impl SmallObjectPool {
    pub fn new() -> Self {
        Self::with_limits(SLAB_BYTES, MIN_BLOCKS_PER_SLAB)
    }

    /// Test seam: same behaviour with smaller slabs so refill/drain
    /// cycles are reachable without allocating thousands of blocks.
    pub fn with_limits(slab_bytes: usize, min_blocks_per_slab: usize) -> Self {
        Self {
            slab_bytes,
            min_blocks_per_slab,
            inner: Mutex::new(Inner {
                owner: None,
                local: std::array::from_fn(|_| Vec::new()),
                remote: std::array::from_fn(|_| Vec::new()),
                slabs: 0,
                slab_bytes_retained: 0,
                stats: PoolStats::default(),
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn blocks_per_slab(&self, class: usize) -> usize {
        self.min_blocks_per_slab
            .max(self.slab_bytes / CLASS_SIZES[class])
    }

    /// `bindOwnerThread`: the first caller becomes the owner; a later
    /// bind from a different thread is silently ignored (that thread
    /// simply falls back to the heap).
    pub fn bind_owner_thread(&self) {
        let mut inner = self.lock();
        if inner.owner.is_none() {
            inner.owner = Some(std::thread::current().id());
        }
    }

    pub fn owner_bound(&self) -> bool {
        self.lock().owner.is_some()
    }

    pub fn is_current_thread_owner(&self) -> bool {
        self.lock().owner == Some(std::thread::current().id())
    }

    /// `allocate`.
    pub fn allocate(&self, payload_size: usize) -> PooledAllocation {
        let mut inner = self.lock();
        inner.stats.alloc_calls += 1;

        let class = class_for_payload_size(payload_size);
        if class == FALLBACK_CLASS {
            inner.stats.fallback_size_alloc_calls += 1;
            inner.stats.max_fallback_payload_size = inner
                .stats
                .max_fallback_payload_size
                .max(payload_size as u64);
            return allocate_fallback(payload_size);
        }
        let class = class as usize;

        // becomeOwnerOrIsOwner: the first pooled-size allocation claims
        // ownership if nobody bound it. Oversized allocations above do
        // not claim it.
        let current = std::thread::current().id();
        match inner.owner {
            None => inner.owner = Some(current),
            Some(owner) if owner != current => {
                inner.stats.fallback_thread_alloc_calls += 1;
                // Note: the original does not update
                // maxFallbackPayloadSize on this path. Preserved.
                return allocate_fallback(payload_size);
            }
            Some(_) => {}
        }

        inner.stats.pooled_alloc_calls += 1;
        inner.stats.alloc_by_class[class] += 1;

        if inner.local[class].is_empty() {
            // drainRemoteIntoEmptyLocal: only ever into an empty local
            // list, and only counted when something actually drained.
            if !inner.remote[class].is_empty() {
                inner.stats.remote_drain_calls += 1;
            }
            inner.local[class] = std::mem::take(&mut inner.remote[class]);
            if inner.local[class].is_empty() {
                self.refill(&mut inner, class);
            }
        }

        let mut block = inner.local[class].pop().expect("refill guarantees a block");
        if block.bytes.len() != CLASS_SIZES[class] {
            block.bytes.resize(CLASS_SIZES[class], 0);
        }
        AllocationHeader {
            magic: MAGIC,
            class_index: class as u16,
            reserved: 0,
        }
        .write_into(&mut block.bytes);
        block
    }

    fn refill(&self, inner: &mut Inner, class: usize) {
        inner.stats.slab_refill_calls += 1;
        inner.stats.refill_by_class[class] += 1;

        let block_count = self.blocks_per_slab(class);
        let slab = inner.slabs;
        inner.slabs += 1;
        inner.slab_bytes_retained += block_count * CLASS_SIZES[class];

        // The original links blocks in ascending order, so the last
        // block of the slab is handed out first.
        for index in 0..block_count {
            inner.local[class].push(PooledAllocation {
                bytes: Vec::new(),
                origin: Some((slab, index)),
            });
        }
    }

    /// `deallocate`. `None` models the null pointer.
    pub fn deallocate(&self, block: Option<PooledAllocation>) -> DeallocateOutcome {
        let Some(block) = block else {
            return DeallocateOutcome::Null;
        };
        let Some(header) = block.header() else {
            return DeallocateOutcome::InvalidMagic;
        };
        if header.magic != MAGIC {
            return DeallocateOutcome::InvalidMagic;
        }

        let mut inner = self.lock();
        if header.class_index == FALLBACK_CLASS {
            inner.stats.fallback_free_calls += 1;
            return DeallocateOutcome::Fallback;
        }
        if header.class_index as usize >= CLASS_COUNT {
            return DeallocateOutcome::InvalidClass;
        }
        let class = header.class_index as usize;

        if inner.owner == Some(std::thread::current().id()) {
            inner.local[class].push(block);
            DeallocateOutcome::PooledLocal
        } else {
            inner.stats.remote_free_calls += 1;
            inner.remote[class].push(block);
            DeallocateOutcome::PooledRemote
        }
    }

    pub fn stats(&self) -> PoolStats {
        self.lock().stats.clone()
    }

    pub fn reset_stats(&self) {
        self.lock().stats.reset();
    }

    pub fn dump_stats(&self) {
        for line in self.stats().dump_lines() {
            eprintln!("{line}");
        }
    }

    pub fn local_free_count(&self, class: usize) -> usize {
        self.lock().local[class].len()
    }

    pub fn remote_free_count(&self, class: usize) -> usize {
        self.lock().remote[class].len()
    }

    pub fn slab_count(&self) -> u64 {
        self.lock().slabs
    }

    /// Bytes the original would be holding in slabs (never returned to
    /// the OS for the process lifetime).
    pub fn slab_bytes_retained(&self) -> usize {
        self.lock().slab_bytes_retained
    }
}

/// `allocateFallback`: one heap block, header + aligned payload.
fn allocate_fallback(payload_size: usize) -> PooledAllocation {
    let total_size = align_up(HEADER_SIZE.saturating_add(payload_size.max(1)), ALIGNMENT);
    let mut bytes = vec![0u8; total_size];
    AllocationHeader {
        magic: MAGIC,
        class_index: FALLBACK_CLASS,
        reserved: 0,
    }
    .write_into(&mut bytes);
    PooledAllocation {
        bytes,
        origin: None,
    }
}

/// `pooledObjectResource`: intentionally process-lifetime, because map
/// objects can be destroyed from detached threads.
fn pooled_object_resource() -> &'static SmallObjectPool {
    static POOL: OnceLock<SmallObjectPool> = OnceLock::new();
    POOL.get_or_init(SmallObjectPool::new)
}

/// `rme::allocatePooledObject`.
pub fn allocate_pooled_object(size: usize) -> PooledAllocation {
    pooled_object_resource().allocate(size)
}

/// `rme::deallocatePooledObject`.
pub fn deallocate_pooled_object(block: Option<PooledAllocation>) -> DeallocateOutcome {
    pooled_object_resource().deallocate(block)
}

/// `rme::bindPooledObjectOwnerThread` (called from `GUI::LoadMap`).
pub fn bind_pooled_object_owner_thread() {
    pooled_object_resource().bind_owner_thread();
}

/// `rme::resetPooledObjectStats`: no-op unless statistics were compiled
/// in, as in the original's default build.
pub fn reset_pooled_object_stats() {
    if STATS_ENABLED {
        pooled_object_resource().reset_stats();
    }
}

/// `rme::dumpPooledObjectStats`: no-op unless statistics were compiled
/// in, as in the original's default build.
pub fn dump_pooled_object_stats() {
    if STATS_ENABLED {
        pooled_object_resource().dump_stats();
    }
}

/// Snapshot of the process-global pool's statistics (always tracked in
/// this port, unlike the original's compile-time gate).
pub fn pooled_object_stats() -> PoolStats {
    pooled_object_resource().stats()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn class_selection_boundaries() {
        // Header (16) + payload, aligned to 16, first fitting class.
        assert_eq!(class_for_payload_size(0), 0); // 16+1 -> 32
        assert_eq!(class_for_payload_size(16), 0); // 32
        assert_eq!(class_for_payload_size(17), 1); // 48
        assert_eq!(class_for_payload_size(32), 1); // 48
        assert_eq!(class_for_payload_size(33), 2); // 64
        assert_eq!(class_for_payload_size(112), 6); // 128
        assert_eq!(class_for_payload_size(113), 7); // 160
        assert_eq!(class_for_payload_size(1008), 15); // 1024
        assert_eq!(class_for_payload_size(1009), FALLBACK_CLASS);
        assert_eq!(class_for_payload_size(usize::MAX), FALLBACK_CLASS);
        // Lookup table: unit 0 and 1 both land in the 32-byte class,
        // the top unit is the largest class, nothing is fallback.
        let lookup = class_lookup();
        assert_eq!(lookup[0], 0);
        assert_eq!(lookup[2], 0);
        assert_eq!(lookup[3], 1);
        assert_eq!(lookup[64], 15);
        assert!(lookup.iter().all(|&class| class != FALLBACK_CLASS));
        // Slab geometry under the original limits.
        assert_eq!(blocks_per_slab(0), 131_072);
        assert_eq!(blocks_per_slab(15), 4096);
    }

    #[test]
    fn pooled_allocate_header_lifo_and_reuse() {
        let pool = SmallObjectPool::with_limits(96, 2); // 3 blocks of 32
        let mut first = pool.allocate(16);
        assert_eq!(first.block_size(), 32);
        assert_eq!(first.payload_capacity(), 16);
        assert_eq!(
            first.header(),
            Some(AllocationHeader {
                magic: MAGIC,
                class_index: 0,
                reserved: 0,
            })
        );
        // Refill links ascending, so the last block comes out first.
        assert_eq!(first.origin(), Some((0, 2)));
        let second = pool.allocate(1);
        assert_eq!(second.origin(), Some((0, 1)));
        assert_eq!(pool.slab_count(), 1);
        assert_eq!(pool.slab_bytes_retained(), 96);
        assert_eq!(pool.local_free_count(0), 1);

        first.payload_mut()[0] = 0xAB;
        assert_eq!(pool.deallocate(Some(first)), DeallocateOutcome::PooledLocal);
        // LIFO: the just-freed block is reused, payload bytes intact
        // (only the header is rewritten).
        let reused = pool.allocate(16);
        assert_eq!(reused.origin(), Some((0, 2)));
        assert_eq!(reused.payload()[0], 0xAB);
        let stats = pool.stats();
        assert_eq!(stats.alloc_calls, 3);
        assert_eq!(stats.pooled_alloc_calls, 3);
        assert_eq!(stats.alloc_by_class[0], 3);
        assert_eq!(stats.slab_refill_calls, 1);
        assert_eq!(stats.refill_by_class[0], 1);
    }

    #[test]
    fn refill_again_when_slab_exhausted() {
        let pool = SmallObjectPool::with_limits(32, 1); // 1 block per slab
        let a = pool.allocate(16);
        let b = pool.allocate(16);
        assert_eq!(a.origin(), Some((0, 0)));
        assert_eq!(b.origin(), Some((1, 0)));
        assert_eq!(pool.slab_count(), 2);
        assert_eq!(pool.stats().refill_by_class[0], 2);
    }

    #[test]
    fn oversized_falls_back_without_claiming_ownership() {
        let pool = SmallObjectPool::with_limits(96, 2);
        let big = pool.allocate(5000);
        assert!(big.is_fallback());
        assert_eq!(big.block_size(), align_up(16 + 5000, 16));
        assert!(big.payload_capacity() >= 5000);
        // The size check runs before the owner check: no claim.
        assert!(!pool.owner_bound());
        assert_eq!(pool.deallocate(Some(big)), DeallocateOutcome::Fallback);
        let stats = pool.stats();
        assert_eq!(stats.fallback_size_alloc_calls, 1);
        assert_eq!(stats.max_fallback_payload_size, 5000);
        assert_eq!(stats.fallback_free_calls, 1);
        assert_eq!(stats.pooled_alloc_calls, 0);
    }

    #[test]
    fn non_owner_thread_falls_back_and_remote_free_drains() {
        let pool = Arc::new(SmallObjectPool::with_limits(32, 1));
        pool.bind_owner_thread();
        // Re-binding from another thread is ignored.
        let other = Arc::clone(&pool);
        std::thread::spawn(move || other.bind_owner_thread())
            .join()
            .unwrap();
        assert!(pool.is_current_thread_owner());

        let block = pool.allocate(16);
        assert_eq!(block.origin(), Some((0, 0)));

        // A non-owner allocation of pooled size falls back to the heap
        // and does not touch max_fallback_payload_size.
        let other = Arc::clone(&pool);
        let fallback = std::thread::spawn(move || other.allocate(16))
            .join()
            .unwrap();
        assert!(fallback.is_fallback());
        assert_eq!(pool.stats().fallback_thread_alloc_calls, 1);
        assert_eq!(pool.stats().max_fallback_payload_size, 0);
        assert_eq!(pool.deallocate(Some(fallback)), DeallocateOutcome::Fallback);

        // Freeing the pooled block from another thread parks it remote;
        // the owner's next allocation (local empty) drains it instead of
        // refilling.
        let other = Arc::clone(&pool);
        let outcome = std::thread::spawn(move || other.deallocate(Some(block)))
            .join()
            .unwrap();
        assert_eq!(outcome, DeallocateOutcome::PooledRemote);
        assert_eq!(pool.remote_free_count(0), 1);
        let drained = pool.allocate(16);
        assert_eq!(drained.origin(), Some((0, 0)));
        assert_eq!(pool.slab_count(), 1);
        let stats = pool.stats();
        assert_eq!(stats.remote_free_calls, 1);
        assert_eq!(stats.remote_drain_calls, 1);
        assert_eq!(stats.slab_refill_calls, 1);
    }

    #[test]
    fn first_pooled_allocation_claims_ownership() {
        let pool = Arc::new(SmallObjectPool::with_limits(96, 2));
        let other = Arc::clone(&pool);
        let block = std::thread::spawn(move || other.allocate(16))
            .join()
            .unwrap();
        assert!(!block.is_fallback());
        assert!(pool.owner_bound());
        assert!(!pool.is_current_thread_owner());
        // This thread now falls back, and freeing the other thread's
        // block here is a remote free.
        assert!(pool.allocate(16).is_fallback());
        assert_eq!(
            pool.deallocate(Some(block)),
            DeallocateOutcome::PooledRemote
        );
    }

    #[test]
    fn invalid_blocks_are_rejected() {
        let pool = SmallObjectPool::with_limits(96, 2);
        assert_eq!(pool.deallocate(None), DeallocateOutcome::Null);
        // Too short to even hold a header.
        assert_eq!(
            pool.deallocate(Some(PooledAllocation::from_block_bytes(vec![0; 8]))),
            DeallocateOutcome::InvalidMagic
        );
        // Wrong magic.
        let mut block = pool.allocate(16);
        block.block_bytes_mut()[0] ^= 0xFF;
        assert_eq!(
            pool.deallocate(Some(block)),
            DeallocateOutcome::InvalidMagic
        );
        // Valid magic, impossible class: just past the last class, an
        // arbitrary value, and just below the fallback marker.
        for class_index in [CLASS_COUNT as u16, 42, FALLBACK_CLASS - 1] {
            let mut bytes = vec![0u8; 64];
            AllocationHeader {
                magic: MAGIC,
                class_index,
                reserved: 0,
            }
            .write_into(&mut bytes);
            assert_eq!(
                pool.deallocate(Some(PooledAllocation::from_block_bytes(bytes))),
                DeallocateOutcome::InvalidClass
            );
        }
        // Nothing was returned to any freelist by the rejects: the one
        // real block is gone, the remaining two slab blocks stay.
        assert_eq!(pool.local_free_count(0), 2);
    }

    #[test]
    fn every_class_boundary_and_header_layout() {
        // The largest payload of each class lands in it; one byte more
        // moves to the next class (or the fallback past the largest).
        for (class, &block_size) in CLASS_SIZES.iter().enumerate() {
            let largest = block_size - HEADER_SIZE;
            assert_eq!(class_for_payload_size(largest), class as u16);
            let expected_next = if class + 1 < CLASS_COUNT {
                (class + 1) as u16
            } else {
                FALLBACK_CLASS
            };
            assert_eq!(class_for_payload_size(largest + 1), expected_next);
        }
        // Header fields are native-endian at fixed offsets, reserved 0,
        // and the padding up to the payload stays zeroed.
        let pool = SmallObjectPool::with_limits(96, 2);
        let mut block = pool.allocate(16);
        let bytes = block.block_bytes_mut();
        assert_eq!(&bytes[0..4], &MAGIC.to_ne_bytes());
        assert_eq!(&bytes[4..6], &0u16.to_ne_bytes());
        assert_eq!(&bytes[6..HEADER_SIZE], &[0; 10]);
    }

    #[test]
    fn remote_frees_drain_lifo_only_into_an_empty_local_list() {
        let pool = Arc::new(SmallObjectPool::with_limits(128, 2)); // 4 blocks
        pool.bind_owner_thread();
        // Refill links ascending: a, b, c, d are blocks 3, 2, 1, 0.
        let a = pool.allocate(16);
        let b = pool.allocate(16);
        let c = pool.allocate(16);
        let _d = pool.allocate(16);
        assert_eq!(pool.local_free_count(0), 0);
        // a returns locally; b then c park remotely (list c -> b).
        assert_eq!(pool.deallocate(Some(a)), DeallocateOutcome::PooledLocal);
        for block in [b, c] {
            let other = Arc::clone(&pool);
            let outcome = std::thread::spawn(move || other.deallocate(Some(block)))
                .join()
                .unwrap();
            assert_eq!(outcome, DeallocateOutcome::PooledRemote);
        }
        // Local list non-empty: allocation takes a, remote stays parked
        // and no drain is counted.
        assert_eq!(pool.allocate(16).origin(), Some((0, 3)));
        assert_eq!(pool.remote_free_count(0), 2);
        assert_eq!(pool.stats().remote_drain_calls, 0);
        // Local list dry: drain hands out c first, then b (remote LIFO),
        // without refilling a slab.
        assert_eq!(pool.allocate(16).origin(), Some((0, 1)));
        assert_eq!(pool.allocate(16).origin(), Some((0, 2)));
        assert_eq!(pool.stats().remote_drain_calls, 1);
        assert_eq!(pool.slab_count(), 1);
    }

    #[test]
    fn deallocate_before_any_owner_bound_goes_remote() {
        let pool = SmallObjectPool::with_limits(96, 2);
        // A foreign pooled block freed with no owner bound: the freeing
        // thread is not the owner, so it parks on the remote list and
        // does not claim ownership.
        let mut bytes = vec![0u8; CLASS_SIZES[0]];
        AllocationHeader {
            magic: MAGIC,
            class_index: 0,
            reserved: 0,
        }
        .write_into(&mut bytes);
        assert_eq!(
            pool.deallocate(Some(PooledAllocation::from_block_bytes(bytes))),
            DeallocateOutcome::PooledRemote
        );
        assert!(!pool.owner_bound());
        // A fallback free likewise claims nothing.
        let big = pool.allocate(5000);
        assert_eq!(pool.deallocate(Some(big)), DeallocateOutcome::Fallback);
        assert!(!pool.owner_bound());
        // The first pooled allocation claims ownership and drains the
        // parked block instead of refilling a slab.
        let block = pool.allocate(16);
        assert!(pool.is_current_thread_owner());
        assert_eq!(block.origin(), None);
        assert_eq!(pool.slab_count(), 0);
        assert_eq!(pool.stats().remote_drain_calls, 1);
    }

    #[test]
    fn fallback_precedence_and_max_payload() {
        let pool = Arc::new(SmallObjectPool::with_limits(96, 2));
        pool.bind_owner_thread();
        // Oversized from a non-owner thread: the size check runs first,
        // so it counts as a size fallback (and updates the max), not a
        // thread fallback.
        let other = Arc::clone(&pool);
        let big = std::thread::spawn(move || other.allocate(3000))
            .join()
            .unwrap();
        assert!(big.is_fallback());
        let stats = pool.stats();
        assert_eq!(stats.fallback_size_alloc_calls, 1);
        assert_eq!(stats.fallback_thread_alloc_calls, 0);
        assert_eq!(stats.max_fallback_payload_size, 3000);
        // A smaller later fallback does not shrink the max.
        let _smaller = pool.allocate(2000);
        assert_eq!(pool.stats().max_fallback_payload_size, 3000);
        // Zero payload from a non-owner thread still gets the 1-byte
        // minimum, aligned up to a 32-byte fallback block.
        let other = Arc::clone(&pool);
        let zero = std::thread::spawn(move || other.allocate(0))
            .join()
            .unwrap();
        assert!(zero.is_fallback());
        assert_eq!(zero.block_size(), 32);
        assert_eq!(pool.stats().fallback_thread_alloc_calls, 1);
    }

    #[test]
    fn reset_stats_keeps_owner_freelists_and_slabs() {
        let pool = SmallObjectPool::with_limits(96, 2);
        let block = pool.allocate(16);
        assert_eq!(pool.deallocate(Some(block)), DeallocateOutcome::PooledLocal);
        pool.reset_stats();
        assert_eq!(pool.stats(), PoolStats::default());
        // Owner, freelist and slab accounting survive the reset: the
        // next allocation reuses the freed block without a refill.
        assert!(pool.is_current_thread_owner());
        assert_eq!(pool.slab_count(), 1);
        let reused = pool.allocate(16);
        assert_eq!(reused.origin(), Some((0, 2)));
        assert_eq!(pool.stats().slab_refill_calls, 0);
        assert_eq!(pool.stats().alloc_by_class[0], 1);
        // The process-global functions stay no-ops in the default
        // (stats compiled out) configuration.
        const _: () = assert!(!STATS_ENABLED);
    }

    #[test]
    fn stats_dump_lines_and_reset() {
        let pool = SmallObjectPool::with_limits(96, 2);
        let _a = pool.allocate(16);
        let _big = pool.allocate(2000);
        let lines = pool.stats().dump_lines();
        assert_eq!(
            lines[0],
            "[object_pool] alloc=2 pooled=1 fallback_size=1 fallback_thread=0 \
             fallback_free=0 remote_free=0 remote_drain=0 slab_refill=1 \
             max_fallback_payload=2000"
        );
        assert_eq!(
            lines[1],
            "[object_pool] class=0 block_size=32 alloc=1 refill=1"
        );
        assert_eq!(lines.len(), 2);
        pool.reset_stats();
        assert_eq!(pool.stats(), PoolStats::default());
        assert_eq!(pool.stats().dump_lines().len(), 1);
    }
}
