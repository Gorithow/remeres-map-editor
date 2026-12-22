//! Port of `source/lua/lua_engine.{h,cpp}` (`LuaEngine`): sandboxed
//! Lua state, `print` routed to a callback (collected when none is
//! set, where the original writes `[Lua] ...` to stdout), relative
//! `dofile`/`loadfile` confined to the running script's directory,
//! text-only `load` (file chunks keep the original `load_file`
//! text-or-binary mode), and the original error wording. Scripts
//! run on a Lua thread so a modal `Dialog:show()` can yield to the
//! host (the wx nested modal loop, egui-style); `execute_string`
//! stays synchronous, where `show` returns the initial values.
//!
//! The engine's own Lua-visible functions (`print`, `dofile`,
//! `loadfile`) are Lua wrappers around Rust helpers that report
//! failures as `(false, message)` pairs, so a script catching one
//! with `pcall` sees the plain error string sol2 throws, not an
//! mlua userdata error object.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use mlua::{ChunkMode, FromLua, Function, Lua, MultiValue, Thread, ThreadStatus, Value};

/// `Fn`, not `FnMut`, so a callback may print again (the original
/// `std::function` recurses freely).
type PrintCallback = Rc<RefCell<Option<Rc<dyn Fn(&str)>>>>;

pub struct LuaEngine {
    lua: Option<Lua>,
    /// Shared with the `dofile` helper: a failed nested
    /// `executeFile` sets it even when the outer script continues.
    last_error: Rc<RefCell<String>>,
    print_callback: PrintCallback,
    print_output: Rc<RefCell<Vec<String>>>,
    current_script_dir: Rc<RefCell<String>>,
}

impl Default for LuaEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LuaEngine {
    pub fn new() -> Self {
        Self {
            lua: None,
            last_error: Rc::new(RefCell::new(String::new())),
            print_callback: Rc::new(RefCell::new(None)),
            print_output: Rc::new(RefCell::new(Vec::new())),
            current_script_dir: Rc::new(RefCell::new(String::new())),
        }
    }

    pub fn is_initialized(&self) -> bool {
        self.lua.is_some()
    }

    pub fn last_error(&self) -> String {
        self.last_error.borrow().clone()
    }

    fn set_last_error(&self, error: String) {
        *self.last_error.borrow_mut() = error;
    }

    /// Lines printed by scripts since the last drain (only collected
    /// while no print callback is installed).
    pub fn take_print_output(&self) -> Vec<String> {
        std::mem::take(&mut self.print_output.borrow_mut())
    }

    /// `setPrintCallback`: also re-registers the engine `print`,
    /// undoing any replacement a script made.
    pub fn set_print_callback(&mut self, callback: impl Fn(&str) + 'static) {
        *self.print_callback.borrow_mut() = Some(Rc::new(callback));
        if let Some(lua) = &self.lua {
            let _ = self.register_print(lua);
        }
    }

    /// The underlying state, for API registration (`getState`).
    pub fn state(&self) -> Option<&Lua> {
        self.lua.as_ref()
    }

    pub fn initialize(&mut self) -> bool {
        if self.lua.is_some() {
            return true;
        }
        // Original opens base/package/coroutine/string/table/math/
        // utf8/os; mlua opens everything, so io/debug are removed in
        // the sandbox step below.
        let lua = Lua::new();
        match self
            .setup_sandbox(&lua)
            .and_then(|()| self.register_print(&lua))
        {
            Ok(()) => {
                self.lua = Some(lua);
                true
            }
            Err(error) => {
                self.set_last_error(format!(
                    "Failed to initialize Lua engine: {}",
                    sol_error_message(&error)
                ));
                false
            }
        }
    }

    pub fn shutdown(&mut self) {
        // Original returns early when uninitialized, keeping any
        // print callback installed before `initialize`.
        if self.lua.is_none() {
            return;
        }
        *self.print_callback.borrow_mut() = None;
        self.lua = None;
    }

    fn register_print(&self, lua: &Lua) -> mlua::Result<()> {
        let callback = Rc::clone(&self.print_callback);
        let output = Rc::clone(&self.print_output);
        // Helper reports `(false, message)` instead of throwing, so
        // the Lua wrapper raises the plain sol2-style string.
        let helper = lua.create_function(move |lua, args: MultiValue| {
            let mut parts = Vec::new();
            for value in args {
                // `handlePrint` looks `tostring` up per argument.
                let converted = lua
                    .globals()
                    .get::<Function>("tostring")
                    .and_then(|tostring| tostring.call::<String>(value));
                match converted {
                    Ok(part) => parts.push(part),
                    Err(error) => {
                        return Ok((
                            false,
                            Value::String(lua.create_string(sol_error_message(&error))?),
                        ))
                    }
                }
            }
            let line = parts.join("\t");
            // Clone the callback out so it may print recursively.
            let callback = callback.borrow().clone();
            if let Some(callback) = callback {
                callback(&line);
            } else {
                output.borrow_mut().push(line);
            }
            Ok((true, Value::Nil))
        })?;
        let print = wrap_helper(
            lua,
            helper,
            "return function(...)\n\
             \tlocal ok, err = helper(...)\n\
             \tif not ok then error(err, 0) end\n\
             end",
        )?;
        lua.globals().set("print", print)
    }

    fn setup_sandbox(&self, lua: &Lua) -> mlua::Result<()> {
        let globals = lua.globals();
        if let Ok(os) = globals.get::<mlua::Table>("os") {
            for name in [
                "execute",
                "exit",
                "remove",
                "rename",
                "tmpname",
                "getenv",
                "setlocale",
            ] {
                os.set(name, Value::Nil)?;
            }
        }
        globals.set("io", Value::Nil)?;
        globals.set("debug", Value::Nil)?;
        if let Ok(package) = globals.get::<mlua::Table>("package") {
            for name in ["loadlib", "path", "cpath", "searchpath"] {
                package.set(name, Value::Nil)?;
            }
            // The original never opens io/debug, so they are absent
            // from `package.loaded` too; leaving mlua's entries
            // would let `require('io')` hand the library back.
            if let Ok(loaded) = package.get::<mlua::Table>("loaded") {
                loaded.set("io", Value::Nil)?;
                loaded.set("debug", Value::Nil)?;
            }
            if let Ok(searchers) = package.get::<mlua::Table>("searchers") {
                // Disable the Lua file / C / all-in-one searchers.
                for index in [2, 3, 4] {
                    searchers.set(index, Value::Nil)?;
                }
            }
        }

        // `dofile`/`loadfile` call the chunk from Lua (xpcall),
        // not from Rust: a modal `Dialog:show()` inside the
        // nested file must yield across it, and a yield cannot
        // cross a Rust callback boundary. The helpers only
        // resolve/load and hand back dir/error bookkeeping
        // closures; sanitize/argument failures still become
        // `(false, message)` for the wrapper to throw, like the
        // original's `sol::error` throws, and a failing nested
        // script just makes `dofile` return false.
        let dir = Rc::clone(&self.current_script_dir);
        let last_error = Rc::clone(&self.last_error);
        let dofile_helper = lua.create_function(move |lua, filename: Value| {
            let outcome = filename_arg(lua, &filename).and_then(|filename| {
                let clean = sanitize_script_path(&dir.borrow(), &filename)?;
                Ok(format!("{}/{clean}", dir.borrow()))
            });
            let full = match outcome {
                Ok(full) => full,
                Err(message) => {
                    return Ok(MultiValue::from_vec(vec![
                        Value::Boolean(false),
                        Value::String(lua.create_string(message)?),
                    ]));
                }
            };
            let chunk = match load_file_chunk(lua, &full) {
                Ok(chunk) => chunk,
                Err(error) => {
                    *last_error.borrow_mut() = format!("Failed to load script '{full}': {error}");
                    // `(true, nil)`: the wrapper returns false.
                    return Ok(MultiValue::from_vec(vec![Value::Boolean(true), Value::Nil]));
                }
            };
            let (set_dir, restore_dir, record) = chunk_bookkeeping(lua, &dir, &last_error, &full)?;
            Ok(MultiValue::from_vec(vec![
                Value::Boolean(true),
                Value::Function(chunk),
                Value::Function(set_dir),
                Value::Function(restore_dir),
                Value::Function(record),
            ]))
        })?;
        let dofile = wrap_helper(
            lua,
            dofile_helper,
            "return function(filename)\n\
             \tlocal ok, chunk, set_dir, restore_dir, record = helper(filename)\n\
             \tif not ok then error(chunk, 0) end\n\
             \tif chunk == nil then return false end\n\
             \tlocal saved = set_dir()\n\
             \tlocal ok2, err = xpcall(chunk, record)\n\
             \trestore_dir(saved)\n\
             \treturn record(ok2, err)\n\
             end",
        )?;
        globals.set("dofile", dofile)?;

        let dir = Rc::clone(&self.current_script_dir);
        let last_error = Rc::clone(&self.last_error);
        let loadfile_helper = lua.create_function(move |lua, filename: Value| {
            let outcome = filename_arg(lua, &filename).and_then(|filename| {
                let clean = sanitize_script_path(&dir.borrow(), &filename)?;
                Ok(format!("{}/{clean}", dir.borrow()))
            });
            let full = match outcome {
                Ok(full) => full,
                Err(message) => {
                    return Ok(MultiValue::from_vec(vec![
                        Value::Boolean(false),
                        Value::String(lua.create_string(message)?),
                    ]));
                }
            };
            let chunk = match load_file_chunk(lua, &full) {
                Ok(chunk) => chunk,
                Err(message) => {
                    return Ok(MultiValue::from_vec(vec![
                        Value::Boolean(false),
                        Value::String(lua.create_string(message)?),
                    ]));
                }
            };
            let (set_dir, restore_dir, record) = chunk_bookkeeping(lua, &dir, &last_error, &full)?;
            Ok(MultiValue::from_vec(vec![
                Value::Boolean(true),
                Value::Function(chunk),
                Value::Function(set_dir),
                Value::Function(restore_dir),
                Value::Function(record),
            ]))
        })?;
        let loadfile = wrap_helper(
            lua,
            loadfile_helper,
            "return function(filename)\n\
             \tlocal ok, chunk, set_dir, restore_dir, record = helper(filename)\n\
             \tif not ok then error(chunk, 0) end\n\
             \treturn function(...)\n\
             \t\tlocal saved = set_dir()\n\
             \t\tlocal ok2, result = xpcall(chunk, record, ...)\n\
             \t\trestore_dir(saved)\n\
             \t\tif not ok2 then error(result, 0) end\n\
             \t\treturn result\n\
             \tend\n\
             end",
        )?;
        globals.set("loadfile", loadfile)?;

        lua.load(
            "local old_load = load\n\
             _G.load = function(chunk, chunkname, mode, env)\n\
             \tif mode and mode ~= \"t\" then\n\
             \t\terror(\"Secure Mode: Binary chunks are disabled.\")\n\
             \tend\n\
             \treturn old_load(chunk, chunkname, \"t\", env)\n\
             end\n",
        )
        .set_name("=[C]")
        .exec()
    }

    pub fn execute_file(&mut self, filepath: &str) -> bool {
        let Some(lua) = self.lua.as_ref() else {
            self.set_last_error("Lua engine not initialized".to_owned());
            return false;
        };
        execute_file_in(lua, &self.current_script_dir, &self.last_error, filepath)
    }

    /// Start a script file on a Lua thread. `Ok(None)` = ran to
    /// completion; `Ok(Some((thread, yielded)))` = suspended at
    /// a modal `Dialog:show()` (the yielded proxy table), to be
    /// resumed with [`LuaEngine::resume_thread`] after the host
    /// closes the dialog.
    pub fn start_file_thread(&mut self, filepath: &str) -> Result<Option<(Thread, Value)>, String> {
        let Some(lua) = self.lua.as_ref() else {
            return Err("Lua engine not initialized".to_owned());
        };
        let function = load_file_chunk(lua, filepath)
            .map_err(|error| format!("Failed to load script '{filepath}': {error}"))?;
        let thread = lua.create_thread(function).map_err(|error| {
            format!(
                "Error executing script '{filepath}': {}",
                sol_error_message(&error)
            )
        })?;
        match self.resume_thread(&thread, filepath)? {
            Some(yielded) => Ok(Some((thread, yielded))),
            None => Ok(None),
        }
    }

    /// Resume a thread suspended at `Dialog:show()`. Same
    /// outcome shape as [`LuaEngine::start_file_thread`].
    pub fn resume_thread(
        &mut self,
        thread: &Thread,
        filepath: &str,
    ) -> Result<Option<Value>, String> {
        self.resume_thread_with(thread, filepath, Value::Nil)
    }

    /// Resume with a value for the yield expression (the
    /// `app.alert` result); `Dialog:show` resumes with nil.
    pub fn resume_thread_with(
        &mut self,
        thread: &Thread,
        filepath: &str,
        value: Value,
    ) -> Result<Option<Value>, String> {
        let saved = self.current_script_dir.borrow().clone();
        *self.current_script_dir.borrow_mut() = parent_dir(filepath);
        let result = thread.resume::<MultiValue>(value);
        *self.current_script_dir.borrow_mut() = saved;
        let values = result.map_err(|error| {
            format!(
                "Error executing script '{filepath}': {}",
                sol_error_message(&error)
            )
        })?;
        if thread.status() == ThreadStatus::Resumable {
            Ok(Some(values.into_iter().next().unwrap_or(Value::Nil)))
        } else {
            Ok(None)
        }
    }

    pub fn execute_string(&mut self, code: &str, chunk_name: &str) -> bool {
        let Some(lua) = self.lua.as_ref() else {
            self.set_last_error("Lua engine not initialized".to_owned());
            return false;
        };
        let chunk = lua
            .load(code)
            .set_name(chunk_name)
            .set_mode(ChunkMode::Text)
            .into_function();
        let function = match chunk {
            Ok(function) => function,
            Err(error) => {
                self.set_last_error(format!(
                    "Failed to load code: {}",
                    sol_error_message(&error)
                ));
                return false;
            }
        };
        match function.call::<MultiValue>(()) {
            Ok(_) => true,
            Err(error) => {
                self.set_last_error(format!(
                    "Error executing code: {}",
                    sol_error_message(&error)
                ));
                false
            }
        }
    }
}

fn parent_dir(filepath: &str) -> String {
    match filepath.rfind(['/', '\\']) {
        Some(slash) => filepath[..slash].to_owned(),
        None => ".".to_owned(),
    }
}

/// Build a Lua wrapper around a Rust helper, capturing the helper
/// and the current `error` as upvalues (inaccessible to scripts
/// without the debug library, which the sandbox withholds). The
/// chunk name makes wrapper frames read as `[C]` in tracebacks,
/// like the original's C++ lambdas.
fn wrap_helper(lua: &Lua, helper: Function, body: &str) -> mlua::Result<Function> {
    let factory: Function = lua
        .load(format!(
            "local error = error\nlocal xpcall = xpcall\nreturn function(helper)\n{body}\nend"
        ))
        .set_name("=[C]")
        .eval()?;
    factory.call(helper)
}

/// sol2's `std::string` argument conversion: strings as-is (lossy
/// here, where the original keeps raw bytes), numbers coerced,
/// anything else a type error.
fn filename_arg(lua: &Lua, value: &Value) -> Result<String, String> {
    String::from_lua(value.clone(), lua).map_err(|_| {
        format!(
            "stack index 1, expected string, received {}",
            value.type_name()
        )
    })
}

/// `sol::state::load_file`: reads the file as bytes and loads it
/// in text-or-binary mode, so bytecode chunks and non-UTF-8
/// source load like the original. The error string is the inner
/// `sol::error` message (`cannot open ...` for unreadable files).
fn load_file_chunk(lua: &Lua, filepath: &str) -> Result<Function, String> {
    let code = std::fs::read(filepath)
        .map_err(|error| format!("cannot open {filepath}: {}", io_error_message(&error)))?;
    lua.load(&code[..])
        .set_name(format!("@{filepath}"))
        .into_function()
        .map_err(|error| sol_error_message(&error))
}

/// `strerror` wording without Rust's ` (os error N)` suffix.
fn io_error_message(error: &std::io::Error) -> String {
    let message = error.to_string();
    match message.rfind(" (os error ") {
        Some(pos) if message.ends_with(')') => message[..pos].to_owned(),
        _ => message,
    }
}

/// The `sol::error::what()` shape: the Lua message (with the
/// protected-call traceback) and no mlua `runtime error:` /
/// `syntax error:` prefix.
fn sol_error_message(error: &mlua::Error) -> String {
    match error {
        mlua::Error::RuntimeError(message) => message.clone(),
        mlua::Error::SyntaxError { message, .. } => message.clone(),
        mlua::Error::CallbackError { cause, traceback } => {
            let cause = sol_error_message(cause);
            if cause.contains("stack traceback:") {
                cause
            } else {
                format!("{cause}\n{}", traceback.trim_end())
            }
        }
        mlua::Error::WithContext { context, cause } => {
            format!("{context}\n{}", sol_error_message(cause))
        }
        other => other.to_string(),
    }
}

/// Dir/error bookkeeping for a chunk the Lua wrapper calls:
/// `set_dir()` switches the current script directory to the
/// chunk's and returns the saved one, `restore_dir(saved)`
/// puts it back. `record` doubles as the xpcall message
/// handler (called with the error value, returns the
/// sol2-shaped message with traceback) and as dofile's
/// finisher (`record(ok, err)` records a failure in
/// `last_error` and returns the bool).
fn chunk_bookkeeping(
    lua: &Lua,
    current_script_dir: &Rc<RefCell<String>>,
    last_error: &Rc<RefCell<String>>,
    filepath: &str,
) -> mlua::Result<(Function, Function, Function)> {
    let dir = Rc::clone(current_script_dir);
    let chunk_dir = parent_dir(filepath);
    let set_dir = lua.create_function(move |_, ()| {
        let saved = dir.borrow().clone();
        *dir.borrow_mut() = chunk_dir.clone();
        Ok(saved)
    })?;
    let dir = Rc::clone(current_script_dir);
    let restore_dir = lua.create_function(move |_, saved: String| {
        *dir.borrow_mut() = saved;
        Ok(())
    })?;
    let last_error = Rc::clone(last_error);
    let filepath = filepath.to_owned();
    let record = lua.create_function(move |lua, args: MultiValue| {
        let mut values = args.into_iter();
        match values.next() {
            // Finisher: record(ok, err).
            Some(Value::Boolean(ok)) => {
                if !ok {
                    let message = match values.next() {
                        Some(Value::String(text)) => text.to_string_lossy(),
                        Some(other) => format!("{other:?}"),
                        None => String::new(),
                    };
                    *last_error.borrow_mut() =
                        format!("Error executing script '{filepath}': {message}");
                }
                Ok(Value::Boolean(ok))
            }
            // Message handler: record(err) -> message string.
            Some(error) => {
                let message = match &error {
                    Value::String(text) => text.to_string_lossy(),
                    other => format!("{other:?}"),
                };
                // No debug library in the sandbox (and
                // `unsafe_code` is forbidden, so mlua cannot
                // load it): synthesize the sol2 traceback shape
                // from the error's own file:line location. Deep
                // frames inside the chunk are lost.
                let traceback = if message.contains("stack traceback:") {
                    message.clone()
                } else {
                    format!("{message}\nstack traceback:\n\t[C]: in ?\n\t{filepath}: in main chunk")
                };
                Ok(Value::String(lua.create_string(traceback.trim_end())?))
            }
            None => Ok(Value::Nil),
        }
    })?;
    Ok((set_dir, restore_dir, record))
}

/// `LuaEngine::executeFile`, shared by `execute_file` and the
/// sandboxed `dofile`: sets the current script directory for the
/// chunk and restores it after, records failures in `last_error`
/// (never cleared on success, like the original) and reports
/// them as `false` instead of throwing.
fn execute_file_in(
    lua: &Lua,
    current_script_dir: &Rc<RefCell<String>>,
    last_error: &Rc<RefCell<String>>,
    filepath: &str,
) -> bool {
    let function = match load_file_chunk(lua, filepath) {
        Ok(function) => function,
        Err(error) => {
            *last_error.borrow_mut() = format!("Failed to load script '{filepath}': {error}");
            return false;
        }
    };
    let saved = current_script_dir.borrow().clone();
    *current_script_dir.borrow_mut() = parent_dir(filepath);
    let result = function.call::<MultiValue>(());
    *current_script_dir.borrow_mut() = saved;
    match result {
        Ok(_) => true,
        Err(error) => {
            *last_error.borrow_mut() = format!(
                "Error executing script '{filepath}': {}",
                sol_error_message(&error)
            );
            false
        }
    }
}

/// `LuaEngine::sanitizeScriptPath`.
fn sanitize_script_path(current_script_dir: &str, filename: &str) -> Result<String, String> {
    if current_script_dir.is_empty() {
        return Err("Script directory not set. Cannot resolve relative path.".to_owned());
    }
    if filename.contains(':') || filename.starts_with(['/', '\\']) {
        return Err("Absolute paths are not allowed. Use paths relative to the script.".to_owned());
    }
    let clean = filename
        .strip_prefix("./")
        .or_else(|| filename.strip_prefix(".\\"))
        .unwrap_or(filename);
    if clean.split(['/', '\\']).any(|segment| segment == "..") {
        return Err("Directory traversal ('..') is not allowed.".to_owned());
    }
    Ok(clean.to_owned())
}

/// Convenience for headless callers: run one script file in a fresh
/// sandboxed engine with the standalone and editor-bound APIs
/// registered (empty editor context: `app.hasMap()` is false),
/// returning its printed lines.
pub fn run_script_file(path: &Path) -> Result<Vec<String>, String> {
    let mut engine = LuaEngine::new();
    if !engine.initialize() {
        return Err(engine.last_error().to_owned());
    }
    let state = engine.state().expect("initialized");
    crate::register_all_apis(state, &crate::LuaEditorContext::empty().shared())
        .map_err(|error| error.to_string())?;
    if engine.execute_file(&path.to_string_lossy()) {
        Ok(engine.take_print_output())
    } else {
        Err(engine.last_error().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> LuaEngine {
        let mut engine = LuaEngine::new();
        assert!(engine.initialize());
        assert!(engine.initialize(), "initialize is idempotent");
        crate::register_standalone_apis(engine.state().unwrap()).unwrap();
        engine
    }

    #[test]
    fn print_and_sandbox() {
        let mut engine = engine();
        assert!(engine.execute_string(
            "print('hello', 42, nil)\n\
             assert(select('#', print('x')) == 0)\n\
             assert(io == nil and debug == nil)\n\
             assert(package.loaded.io == nil and package.loaded.debug == nil)\n\
             assert(not pcall(require, 'io'))\n\
             assert(not pcall(require, 'debug'))\n\
             assert(require('os').execute == nil and require('string') == string)\n\
             assert(os.execute == nil and os.exit == nil and os.remove == nil)\n\
             assert(os.rename == nil and os.tmpname == nil and os.getenv == nil)\n\
             assert(os.setlocale == nil and os.time ~= nil and os.clock ~= nil)\n\
             assert(package.loadlib == nil and package.path == nil)\n\
             assert(package.cpath == nil and package.searchpath == nil)\n\
             assert(package.searchers[1] ~= nil and package.searchers[2] == nil)\n\
             assert(package.searchers[3] == nil and package.searchers[4] == nil)\n\
             assert(_VERSION == 'Lua 5.4')",
            "chunk",
        ));
        assert_eq!(engine.take_print_output(), ["hello\t42\tnil", "x"]);
        // Binary chunks are rejected through the patched load,
        // with the original message as a plain string.
        assert!(engine.execute_string(
            "local ok, err = pcall(load, string.char(27) .. 'Lua', 'x', 'b')\n\
             assert(not ok and type(err) == 'string')\n\
             assert(err == '[C]:4: Secure Mode: Binary chunks are disabled.', err)\n\
             local ok2, err2 = pcall(load, 'return 1', 'x', 'bt')\n\
             assert(not ok2 and err2:find('Binary chunks are disabled', 1, true))\n\
             assert(load('return 1')() == 1)\n\
             assert(load('return 1', 'x', 't', _G)() == 1)",
            "chunk",
        ));
        // Original quirk of the load patch: it forwards `env`
        // explicitly, so a chunk loaded without one gets a nil
        // `_ENV` and cannot reach globals.
        assert!(engine.execute_string(
            "local ok, err = pcall(load('return print'))\n\
             assert(not ok and err:find(\"_ENV\", 1, true), err)\n\
             assert(load('return print', 'x', 't', _G)() == print)",
            "chunk",
        ));
        // `handlePrint` looks `tostring` up per argument.
        assert!(engine.execute_string(
            "local orig = tostring\n\
             tostring = function(v)\n\
               tostring = function(w) return 'second' end\n\
               return 'first'\n\
             end\n\
             print('a', 'b')\n\
             tostring = orig",
            "chunk",
        ));
        assert_eq!(engine.take_print_output(), ["first\tsecond"]);
    }

    #[test]
    fn error_wording() {
        let mut engine = LuaEngine::new();
        assert!(!engine.execute_string("print(1)", "chunk"));
        assert_eq!(engine.last_error(), "Lua engine not initialized");
        assert!(!engine.execute_file("/nonexistent/script.lua"));
        assert_eq!(engine.last_error(), "Lua engine not initialized");
        assert!(engine.initialize());
        assert!(!engine.execute_string("this is not lua", "chunk"));
        assert_eq!(
            engine.last_error(),
            "Failed to load code: [string \"chunk\"]:1: syntax error near 'is'"
        );
        assert!(!engine.execute_string("error('boom')", "chunk"));
        assert!(
            engine
                .last_error()
                .starts_with("Error executing code: [string \"chunk\"]:1: boom\nstack traceback:"),
            "{}",
            engine.last_error()
        );
        assert!(!engine.execute_file("/nonexistent/script.lua"));
        assert_eq!(
            engine.last_error(),
            "Failed to load script '/nonexistent/script.lua': \
             cannot open /nonexistent/script.lua: No such file or directory"
        );
        // Success does not clear the last error.
        assert!(engine.execute_string("print('ok')", "chunk"));
        assert!(engine.last_error().starts_with("Failed to load script"));
    }

    #[test]
    fn dofile_is_confined_to_script_directory() {
        let dir = std::env::temp_dir().join(format!("rme-lua-engine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(
            dir.join("sub/helper.lua"),
            "print('from helper')\nreturn 99, 100\n",
        )
        .unwrap();
        std::fs::write(dir.join("sub/bad.lua"), "error('helper boom')\n").unwrap();
        std::fs::write(
            dir.join("sub/witharg.lua"),
            "local a, b = ...\n\
             assert(dofile('helper.lua'))\n\
             return a + b, 'extra'\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("main.lua"),
            // dofile returns executeFile's bool and a failing
            // nested script does not abort the outer one.
            "assert(dofile('sub/helper.lua') == true)\n\
             assert(dofile('sub/bad.lua') == false)\n\
             assert(dofile('sub/nope.lua') == false)\n\
             assert(dofile(123) == false)\n\
             local chunk = loadfile('./sub/helper.lua')\n\
             assert(chunk() == 99)\n\
             local witharg = loadfile('sub/witharg.lua')\n\
             assert(witharg(20, 22) == 42)\n\
             local ok, err = pcall(dofile, '../escape.lua')\n\
             assert(not ok and type(err) == 'string')\n\
             assert(err == \"Directory traversal ('..') is not allowed.\", err)\n\
             local ok2, err2 = pcall(dofile, '/etc/passwd')\n\
             assert(not ok2 and err2 == 'Absolute paths are not allowed. Use paths relative to the script.', err2)\n\
             assert(not pcall(loadfile, 'C:/windows.lua'))\n\
             assert(not pcall(dofile, 'sub/../sub/helper.lua'))\n\
             local ok3, err3 = pcall(loadfile, 'sub/nope.lua')\n\
             assert(not ok3 and type(err3) == 'string')\n\
             assert(err3:find('cannot open ', 1, true) == 1, err3)\n\
             assert(err3:find('sub/nope.lua: No such file or directory', 1, true), err3)\n\
             local bad = loadfile('sub/bad.lua')\n\
             local ok4, err4 = pcall(bad)\n\
             assert(not ok4 and type(err4) == 'string')\n\
             assert(err4:find('helper boom', 1, true), err4)\n\
             local _, tracebacks = err4:gsub('stack traceback:', '')\n\
             assert(tracebacks == 1, err4)\n\
             local ok5, err5 = pcall(dofile, nil)\n\
             assert(not ok5 and type(err5) == 'string', err5)\n",
        )
        .unwrap();
        let mut engine = engine();
        assert!(
            engine.execute_file(dir.join("main.lua").to_str().unwrap()),
            "{}",
            engine.last_error()
        );
        assert_eq!(
            engine.take_print_output(),
            ["from helper", "from helper", "from helper"]
        );
        // The last nested dofile failure stays in last_error even
        // though the outer script succeeded.
        assert!(
            engine.last_error().contains("cannot open"),
            "{}",
            engine.last_error()
        );
    }

    #[test]
    fn file_chunks_load_as_bytes() {
        // `load_file` in the original is text-or-binary over raw
        // bytes: bytecode chunks and non-UTF-8 source both run,
        // where `execute_string`/`load` stay text-only.
        let dir = std::env::temp_dir().join(format!("rme-lua-engine-bytes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut engine = engine();
        let bytecode = engine
            .state()
            .unwrap()
            .load("print('from bytecode')")
            .into_function()
            .unwrap()
            .dump(false);
        std::fs::write(dir.join("compiled.lua"), &bytecode).unwrap();
        std::fs::write(dir.join("latin1.lua"), b"-- caf\xe9\nprint('latin1 ok')\n").unwrap();
        assert!(
            engine.execute_file(dir.join("compiled.lua").to_str().unwrap()),
            "{}",
            engine.last_error()
        );
        assert!(
            engine.execute_file(dir.join("latin1.lua").to_str().unwrap()),
            "{}",
            engine.last_error()
        );
        assert_eq!(engine.take_print_output(), ["from bytecode", "latin1 ok"]);
    }

    #[test]
    fn lifecycle_and_print_callback() {
        // shutdown before initialize is a no-op and keeps the
        // callback installed for the first initialize.
        let mut engine = LuaEngine::new();
        let lines = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&lines);
        engine.set_print_callback(move |line| sink.borrow_mut().push(line.to_owned()));
        engine.shutdown();
        assert!(engine.initialize());
        assert!(engine.execute_string("print('via callback')", "chunk"));
        assert_eq!(*lines.borrow(), ["via callback"]);
        assert!(engine.take_print_output().is_empty());

        // setPrintCallback re-registers the engine print over a
        // script replacement.
        assert!(engine.execute_string("print = function() end", "chunk"));
        let sink = Rc::clone(&lines);
        engine.set_print_callback(move |line| sink.borrow_mut().push(line.to_owned()));
        assert!(engine.execute_string("print('restored')", "chunk"));
        assert_eq!(lines.borrow().last().unwrap(), "restored");

        // The callback may print recursively.
        let lua = engine.state().unwrap().clone();
        let sink = Rc::clone(&lines);
        engine.set_print_callback(move |line| {
            sink.borrow_mut().push(line.to_owned());
            if line == "outer" {
                lua.globals()
                    .get::<Function>("print")
                    .unwrap()
                    .call::<()>("inner")
                    .unwrap();
            }
        });
        assert!(engine.execute_string("print('outer')", "chunk"));
        assert_eq!(
            lines.borrow().iter().rev().take(2).collect::<Vec<_>>(),
            [&"inner".to_owned(), &"outer".to_owned()]
        );

        // shutdown clears the callback and the state; a fresh
        // initialize starts from a clean sandbox.
        assert!(engine.execute_string("marker = 1", "chunk"));
        engine.shutdown();
        assert!(!engine.is_initialized());
        assert!(!engine.execute_string("print('nope')", "chunk"));
        assert_eq!(engine.last_error(), "Lua engine not initialized");
        assert!(engine.initialize());
        assert!(engine.execute_string(
            "assert(marker == nil and io == nil)\nprint('collected')",
            "chunk"
        ));
        assert_eq!(engine.take_print_output(), ["collected"]);
    }

    #[test]
    fn position_and_color_apis() {
        let mut engine = engine();
        assert!(
            engine.execute_string(
                "local a = Position(100, 200, 7)\n\
             local b = Position{x=1, y=2}\n\
             assert(a.x == 100 and a:isValid())\n\
             assert(not Position():isValid())\n\
             assert(a + b == Position(101, 202, 7))\n\
             assert(tostring(a - b) == 'Position(99, 198, 7)')\n\
             assert(Position.new(1, 2, 3).z == 3)\n\
             a.x = 5 assert(a.x == 5)\n\
             assert(not pcall(Position, 1))\n\
             assert(not pcall(Position, 1, 2))\n\
             assert(not pcall(Position, nil))\n\
             assert(not pcall(function() return Position{x='a'} end))\n\
             assert(not pcall(Color.lighten, {r='a'}, 10))\n\
             assert(Color.hex('').r == 0 and Color.hex('#12345678').r == 52)\n\
             local c = Color.hex('#f80')\n\
             assert(c.r == 255 and c.g == 136 and c.b == 0)\n\
             assert(Color.hex('zzz').r == 0)\n\
             assert(Color.red.r == 220 and Color.rgb(1, 2, 3).g == 2)\n\
             local light = Color.lighten(Color.rgb(0, 0, 0), 100)\n\
             assert(light.r == 0)\n\
             local dark = Color.darken(Color.rgb(255, 255, 255), 50)\n\
             assert(dark.r == 128 and dark.g == 128 and dark.b == 128)",
                "chunk",
            ),
            "{}",
            engine.last_error()
        );
    }

    #[test]
    fn json_api() {
        let mut engine = engine();
        assert!(
            engine.execute_string(
                "assert(json.encode({1, 2.5, 'x', true}) == '[1,2.5,\"x\",true]')\n\
             assert(json.encode({b=1, a=2}) == '{\"a\":2,\"b\":1}')\n\
             assert(json.encode({}) == '{}')\n\
             assert(json.encode(nil) == 'null')\n\
             assert(json.encode({[1]=1, [3]=3}) == '{\"1\":1,\"3\":3}')\n\
             assert(json.encode({[1.5]='a'}) == '{\"1\":\"a\"}')\n\
             assert(json.encode(print) == 'null')\n\
             local pretty = json.encode_pretty({a={1}})\n\
             assert(pretty == '{\\n    \"a\": [\\n        1\\n    ]\\n}', pretty)\n\
             local t = json.decode('{\"a\":[1,null,2.5],\"b\":true}')\n\
             assert(t.a[1] == 1 and t.a[2] == nil and t.a[3] == 2.5 and t.b)\n\
             assert(math.type(json.decode('42')) == 'integer')\n\
             assert(json.decode('not json') == nil)\n\
             assert(json.decode('null') == nil)\n\
             assert(json.encode(json.decode('[3,2,1]')) == '[3,2,1]')\n\
             assert(json.encode(1e-7) == '1e-07', json.encode(1e-7))\n\
             assert(json.encode(1e19) == '1e+19', json.encode(1e19))\n\
             assert(json.encode(0.00001) == '1e-05', json.encode(0.00001))\n\
             assert(json.encode(0.0001) == '0.0001')\n\
             assert(json.encode(1000000000000000.5) == '1.0000000000000005e+15')\n\
             assert(json.encode(123456789012345.5) == '123456789012345.5')\n\
             assert(json.encode({s='1e-7'}) == '{\"s\":\"1e-7\"}')\n\
             assert(json.decode('\\239\\187\\191{\"a\":1}').a == 1)\n\
             assert(not pcall(json.decode, '1e999'))\n\
             assert(json.decode('1e308') > 0)\n\
             assert(json.encode(9223372036854775808.0) == '9.223372036854776e+18')\n\
             assert(json.encode(1626983080611305.8) == '1.6269830806113057e+15', json.encode(1626983080611305.8))\n\
             assert(json.encode(-476.4663769236316) == '-476.46637692363163', json.encode(-476.4663769236316))\n\
             assert(json.encode(2.80827964618071e-115) == '2.8082796461807102e-115')\n\
             assert(json.encode_pretty({v=8.45806646762353e74}):find('8.458066467623529e+74', 1, true))\n\
             assert(json.encode(-9223372036854775808.0) == '-9223372036854775808')\n\
             assert(not pcall(json.decode, '1e-400'))\n\
             assert(not pcall(json.decode, '1e-320'))\n\
             assert(json.decode('0e-999') == 0.0 and math.type(json.decode('0e-999')) == 'float')\n\
             assert(json.decode('\\255') == nil)\n\
             assert(json.decode('-0') == 0 and math.type(json.decode('-0')) == 'integer')\n\
             assert(math.type(json.decode('-0.0')) == 'float')\n\
             assert(math.type(json.decode(42)) == 'integer')\n\
             assert(math.type(json.decode(4.0)) == 'float')\n\
             local deep = string.rep('[', 200) .. '1' .. string.rep(']', 200)\n\
             assert(json.decode(deep) ~= nil)\n\
             assert(json.decode('[1]\\0garbage')[1] == 1)\n\
             assert(json.decode(string.char(255, 254, 91, 0, 49, 0, 93, 0))[1] == 1)\n\
             assert(json.decode('01') == nil and json.decode('1.') == nil)\n\
             assert(json.decode('\\34\\\\ud83d\\\\ude00x\\34') == '\\240\\159\\152\\128x')\n\
             local cyclic = {} cyclic[1] = cyclic\n\
             assert(json.encode(cyclic):find('null', 1, true) ~= nil)\n\
             assert(json.encode({[1e30]='a'}) == '{\"-9223372036854775808\":\"a\"}')\n\
             assert(json.encode({[math.huge]='a'}) == '{\"-9223372036854775808\":\"a\"}')\n\
             assert(json.encode({[-1.5]='a'}) == '{\"-1\":\"a\"}')\n\
             assert(json.decode(123456789012345680.0) == 1.2345678901235e17)\n\
             assert(json.decode(123456789012345680.0) ~= 123456789012345680.0)",
                "chunk",
            ),
            "{}",
            engine.last_error()
        );
    }

    #[test]
    fn noise_api() {
        let mut engine = engine();
        assert!(
            engine.execute_string(
                "local v = noise.simplex(100, 200, 42, 0.08)\n\
             assert(v >= -1 and v <= 1)\n\
             assert(v == noise.simplex(100, 200, 42, 0.08))\n\
             assert(v ~= noise.simplex(100, 200, 43, 0.08))\n\
             for _, f in ipairs({noise.perlin, noise.simplexSmooth, noise.value,\
             noise.valueCubic, noise.fbm, noise.ridged}) do\n\
               local n = f(10, 20)\n\
               assert(n >= -1.01 and n <= 1.01, n)\n\
             end\n\
             assert(noise.perlin3d(1, 2, 3) == noise.perlin3d(1, 2, 3))\n\
             assert(noise.simplex3d(1, 2, 3) ~= noise.simplex(1, 2))\n\
             assert(noise.cellular(5, 5, 1, 0.1, 'manhattan', 'cellValue') ~= nil)\n\
             assert(noise.cellular3d(5, 5, 5) ~= nil)\n\
             assert(noise.fbm(10, 20, 7, {octaves=2, noiseType='perlin'}) ~= noise.fbm(10, 20, 7))\n\
             assert(noise.fbm3d(1, 2, 3, 7, {frequency=0.1}) ~= nil)\n\
             local w = noise.warp(100, 100, 9, {amplitude=10})\n\
             assert(type(w.x) == 'number' and type(w.y) == 'number')\n\
             assert(noise.normalize(-1) == 0 and noise.normalize(1) == 1)\n\
             assert(noise.normalize(0, 10, 20) == 15)\n\
             assert(noise.threshold(0.5, 0.5) and not noise.threshold(0.4, 0.5))\n\
             assert(noise.map(5, 0, 10, 0, 100) == 50)\n\
             assert(noise.clamp(5, 0, 1) == 1 and noise.clamp(-5, 0, 1) == 0)\n\
             assert(noise.lerp(0, 10, 0.25) == 2.5)\n\
             assert(noise.smoothstep(0, 1, 0.5) == 0.5)\n\
             assert(noise.smoothstep(0, 1, -1) == 0 and noise.smoothstep(0, 1, 2) == 1)\n\
             noise.clearCache()\n\
             local grid = noise.generateGrid(0, 0, 2, 1, {seed=5, fractal='fbm'})\n\
             assert(#grid == 2 and #grid[1] == 3)\n\
             assert(grid[2][2] == noise.fbm(1, 1, 5))\n\
             assert(#noise.generateGrid(5, 5, 4, 4) == 0)\n\
             assert(noise.perlin(10, 20, 'x') == noise.perlin(10, 20))\n\
             assert(noise.perlin(10, 20, 4294967297) == noise.perlin(10, 20, 1))\n\
             assert(noise.perlin(10, 20, 42, 'x') == noise.perlin(10, 20, 42))\n\
             assert(noise.perlin('10', '20') == noise.perlin(10, 20))\n\
             assert(noise.fbm(10, 20, 7, 'x') == noise.fbm(10, 20, 7))\n\
             assert(noise.fbm(10, 20, 7, {octaves=4294967298}) == noise.fbm(10, 20, 7, {octaves=2}))\n\
             assert(noise.cellular(5, 5, 1, 0.1, true, true) == noise.cellular(5, 5, 1, 0.1))\n\
             assert(noise.cellular(5, 5, 1, 0.1, string.char(255)) == noise.cellular(5, 5, 1, 0.1))\n\
             assert(noise.normalize(0, 'x', 'y') == noise.normalize(0))\n\
             assert(noise.lerp(3e38, -3e38, 0.5) == 0)\n\
             assert(noise.lerp(1, 2, 1) == 2 and noise.lerp(1, 2, 0) == 1)\n\
             assert(noise.map(0.5, 0, 1, -3e38, 3e38) == 0)\n\
             assert(noise.normalize(1, -3e38, 3e38) == noise.lerp(-3e38, 3e38, 1))\n\
             assert(noise.smoothstep(0, 1, 0/0) ~= noise.smoothstep(0, 1, 0/0))\n\
             local edge = noise.generateGrid(2147483647, 2147483647, 2147483647, 2147483647)\n\
             assert(#edge == 1 and #edge[1] == 1)\n\
             assert(noise.generateGrid(4294967296, 0, 4294967296, 0)[1][1] == noise.simplex(0, 0))",
                "chunk",
            ),
            "{}",
            engine.last_error()
        );
    }
}
