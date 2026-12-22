//! The About window's hidden games (`about_window.cpp`): pressing
//! `t` or `s` in the modal About dialog destroys its children and
//! replaces them with a Tetris or Snake panel. Both games are
//! ported headless here, quirks included; the GUI owns the 16 px
//! cell rendering, the idle timer and the Game Over popup.
//!
//! Shared `GamePanel` behaviour: the idle handler restarts its
//! stopwatch whenever more than `1000 / getFPS()` ms (integer
//! division) have elapsed and only then runs one game step, and
//! only when not paused (`paused_val || dead`). Space toggles the
//! pause, arrow keys unpause and move immediately, Escape closes
//! the dialog unless the game is dead. Randomness is the global
//! `random(low, high)` over the `mt_rand` generator the GUI seeds
//! at startup, so callers pass their [`MtRand`] in.
//!
//! Death is transient in the original: the Game Over popup is
//! shown and `NewGame()` runs right after it, so a game-over
//! event here already carries a fresh board. The GUI pauses the
//! new game while it shows the message, approximating the modal
//! popup.

use crate::common::MtRand;

/// `GamePanel::OnIdle`: a step is due once strictly more than
/// `1000 / fps` ms have elapsed since the stopwatch restarted.
pub fn game_tick_due(elapsed_ms: u64, fps: i32) -> bool {
    elapsed_ms > (1000 / fps.max(1)) as u64
}

/// What a key press or game step produced for the GUI: the
/// original's modal `PopupDialog("Game Over", ...)` text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameEvent {
    None,
    GameOver(String),
}

/// Keys the panels react to (`GamePanel::OnKeyDown` plus each
/// game's `OnKey`; numpad arrows map to the same variants).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameKey {
    Space,
    Up,
    Down,
    Left,
    Right,
}

pub const TETRIS_MAP_WIDTH: usize = 10;
pub const TETRIS_MAP_HEIGHT: usize = 20;
pub const SNAKE_MAP_WIDTH: usize = 20;
pub const SNAKE_MAP_HEIGHT: usize = 20;

/// Tetris cell colours; `Blue` renders with `wxCYAN_BRUSH` and
/// `Steel` with `wxGREY_BRUSH`, as in `TetrisPanel::GetBrush`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TetrisColor {
    #[default]
    None,
    Red,
    Blue,
    Green,
    Steel,
    Yellow,
    Purple,
    White,
}

impl TetrisColor {
    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            TetrisColor::None => (0, 0, 0),
            TetrisColor::Red => (255, 0, 0),
            TetrisColor::Blue => (0, 255, 255),
            TetrisColor::Green => (0, 255, 0),
            TetrisColor::Steel => (128, 128, 128),
            TetrisColor::Yellow => (255, 255, 0),
            TetrisColor::Purple => (128, 0, 255),
            TetrisColor::White => (255, 255, 255),
        }
    }
}

/// `TetrisPanel`. The falling block is a 4x4 structure indexed
/// `[x][y]` at position (`block_x`, `block_y`), which may start
/// at y = -1.
#[derive(Debug, Clone)]
pub struct TetrisGame {
    pub map: [[TetrisColor; TETRIS_MAP_HEIGHT]; TETRIS_MAP_WIDTH],
    pub block: [[TetrisColor; 4]; 4],
    pub block_x: i32,
    pub block_y: i32,
    pub score: i32,
    pub lines: i32,
    paused_val: bool,
    dead: bool,
}

impl TetrisGame {
    pub fn new(rng: &mut MtRand) -> TetrisGame {
        let mut game = TetrisGame {
            map: [[TetrisColor::None; TETRIS_MAP_HEIGHT]; TETRIS_MAP_WIDTH],
            block: [[TetrisColor::None; 4]; 4],
            block_x: 0,
            block_y: 0,
            score: 0,
            lines: 0,
            paused_val: false,
            dead: false,
        };
        game.new_game(rng);
        game
    }

    /// `getFPS`: one step per `lines / 10 + 3` per second.
    pub fn fps(&self) -> i32 {
        self.lines / 10 + 3
    }

    pub fn paused(&self) -> bool {
        self.paused_val || self.dead
    }

    pub fn pause(&mut self) {
        self.paused_val = true;
    }

    pub fn unpause(&mut self) {
        self.paused_val = false;
    }

    /// Escape closes the dialog unless dead (`GamePanel::OnKeyDown`).
    pub fn escape_closes(&self) -> bool {
        !self.dead
    }

    /// The dialog title `AddScore` maintains.
    pub fn title(&self) -> String {
        format!(
            "Canary Map Editor Tetris : {} points  {} lines",
            self.score, self.lines
        )
    }

    /// `NewGame`: note the original spawns the first block before
    /// clearing the map and score (only the RNG draw order and
    /// the title update are observable).
    pub fn new_game(&mut self, rng: &mut MtRand) {
        self.new_block(rng);
        self.score = 0;
        self.lines = 0;
        self.unpause();
        self.dead = false;
        self.map = [[TetrisColor::None; TETRIS_MAP_HEIGHT]; TETRIS_MAP_WIDTH];
    }

    fn add_score(&mut self, lines_added: i32) {
        self.lines += lines_added;
        self.score += lines_added * lines_added * 10;
    }

    /// `GameLoop`: gravity is one step down.
    pub fn step(&mut self, rng: &mut MtRand) -> GameEvent {
        self.move_block(0, 1, rng)
    }

    pub fn on_key(&mut self, key: GameKey, rng: &mut MtRand) -> GameEvent {
        if self.dead {
            return GameEvent::None;
        }
        match key {
            GameKey::Space => {
                if self.paused() {
                    self.unpause();
                } else {
                    self.pause();
                }
                GameEvent::None
            }
            GameKey::Up => {
                self.unpause();
                self.rotate_block();
                GameEvent::None
            }
            GameKey::Down => {
                self.unpause();
                self.move_block(0, 1, rng)
            }
            GameKey::Left => {
                self.unpause();
                self.move_block(-1, 0, rng)
            }
            GameKey::Right => {
                self.unpause();
                self.move_block(1, 0, rng)
            }
        }
    }

    fn block_collision_test(&self, mx: i32, my: i32) -> bool {
        let nx = self.block_x + mx;
        let ny = self.block_y + my;
        for (x, column) in self.block.iter().enumerate() {
            for (y, &color) in column.iter().enumerate() {
                if color != TetrisColor::None
                    && (nx + (x as i32) < 0
                        || nx + (x as i32) > TETRIS_MAP_WIDTH as i32 - 1
                        || ny + (y as i32) < 0
                        || ny + (y as i32) > TETRIS_MAP_HEIGHT as i32 - 1)
                {
                    return true;
                }
            }
        }
        for y in 0..TETRIS_MAP_HEIGHT as i32 {
            for x in 0..TETRIS_MAP_WIDTH as i32 {
                if x >= nx
                    && x < nx + 4
                    && y >= ny
                    && y < ny + 4
                    && self.map[x as usize][y as usize] != TetrisColor::None
                    && self.block[(x - nx) as usize][(y - ny) as usize] != TetrisColor::None
                {
                    return true;
                }
            }
        }
        false
    }

    /// `RemoveRow`: everything above shifts down one; the top row
    /// is never cleared, so it duplicates into the row below
    /// (original quirk, kept).
    fn remove_row(&mut self, row: usize) {
        for column in &mut self.map {
            for y in (1..=row).rev() {
                column[y] = column[y - 1];
            }
        }
    }

    fn new_block(&mut self, rng: &mut MtRand) {
        self.block_x = (TETRIS_MAP_WIDTH / 2) as i32;
        self.block_y = -1;
        self.block = [[TetrisColor::None; 4]; 4];
        // random(FIRST_BLOCK, LAST_BLOCK): tower, square, triangle,
        // L, J, Z, S. Shapes are [x][y] cells as in the original.
        let (color, cells): (TetrisColor, [(usize, usize); 4]) = match rng.random_range(0, 6) {
            0 => {
                self.block_y = 0;
                (TetrisColor::Red, [(1, 0), (1, 1), (1, 2), (1, 3)])
            }
            2 => (TetrisColor::Steel, [(1, 1), (0, 2), (1, 2), (2, 2)]),
            3 => (TetrisColor::Purple, [(2, 1), (1, 1), (1, 2), (1, 3)]),
            4 => (TetrisColor::White, [(1, 1), (2, 1), (2, 2), (2, 3)]),
            5 => (TetrisColor::Yellow, [(0, 1), (1, 1), (1, 2), (2, 2)]),
            6 => (TetrisColor::Green, [(2, 1), (1, 1), (1, 2), (0, 2)]),
            // BLOCK_SQUARE and the switch's default.
            _ => (TetrisColor::Blue, [(1, 1), (1, 2), (2, 1), (2, 2)]),
        };
        for (x, y) in cells {
            self.block[x][y] = color;
        }
    }

    fn move_block(&mut self, x: i32, y: i32, rng: &mut MtRand) -> GameEvent {
        if self.block_collision_test(x, y) {
            if y == 1 {
                if self.block_y < 1 {
                    self.dead = true;
                    let event =
                        GameEvent::GameOver(format!("You reached a score of {}!", self.score));
                    self.new_game(rng);
                    return event;
                }
                for by in 0..4 {
                    for bx in 0..4 {
                        if self.block[bx][by] != TetrisColor::None {
                            let mx = (self.block_x + bx as i32) as usize;
                            let my = (self.block_y + by as i32) as usize;
                            self.map[mx][my] = self.block[bx][by];
                        }
                    }
                }
                let mut cleared = 0;
                for row in 0..TETRIS_MAP_HEIGHT {
                    if (0..TETRIS_MAP_WIDTH).all(|cx| self.map[cx][row] != TetrisColor::None) {
                        self.remove_row(row);
                        cleared += 1;
                    }
                }
                self.add_score(cleared);
                self.new_block(rng);
            }
        } else {
            self.block_x += x;
            self.block_y += y;
        }
        GameEvent::None
    }

    fn rotate_block(&mut self) {
        let mut temp = [[TetrisColor::None; 4]; 4];
        for (x, column) in temp.iter_mut().enumerate() {
            for (y, cell) in column.iter_mut().enumerate() {
                *cell = self.block[y][3 - x];
            }
        }
        for (x, column) in temp.iter().enumerate() {
            for (y, &color) in column.iter().enumerate() {
                if color != TetrisColor::None
                    && (self.block_x + (x as i32) < 0
                        || self.block_x + (x as i32) > TETRIS_MAP_WIDTH as i32 - 1
                        || self.block_y + (y as i32) < 0
                        || self.block_y + (y as i32) > TETRIS_MAP_HEIGHT as i32 - 1)
                {
                    return;
                }
            }
        }
        // The original's collision scan swaps the map bounds
        // (`y < TETRIS_MAPWIDTH`, `x < TETRIS_MAPHEIGHT`), so once
        // the block is at y >= 10 the map is never consulted and
        // rotation can overlap settled cells. Kept.
        for y in 0..TETRIS_MAP_WIDTH as i32 {
            for x in 0..TETRIS_MAP_HEIGHT as i32 {
                if x >= self.block_x
                    && x < self.block_x + 4
                    && y >= self.block_y
                    && y < self.block_y + 4
                    && self.map[x as usize][y as usize] != TetrisColor::None
                    && temp[(x - self.block_x) as usize][(y - self.block_y) as usize]
                        != TetrisColor::None
                {
                    return;
                }
            }
        }
        self.block = temp;
    }
}

/// Snake directions (`SnakePanel`'s anonymous enum).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnakeDir {
    North,
    South,
    West,
    East,
}

/// `SnakePanel`: cells are -1 for the apple, 0 for empty and
/// positive for snake segments decaying by one each step; the
/// head is the cell equal to `length`.
#[derive(Debug, Clone)]
pub struct SnakeGame {
    pub map: [[i32; SNAKE_MAP_HEIGHT]; SNAKE_MAP_WIDTH],
    pub length: i32,
    pub last_dir: SnakeDir,
    paused_val: bool,
    dead: bool,
}

/// The gradient `SnakePanel::Render` paints a segment with:
/// `snook = value / length` against fixed red/green/blue anchors.
pub fn snake_color(value: i32, length: i32) -> (u8, u8, u8) {
    let snook = f64::from(value) / f64::from(length);
    let channel = |anchor: f64| (255.0 * (1.0 - (anchor - snook).abs())) as i32 as u8;
    (channel(0.5), channel(0.0), channel(1.0))
}

impl SnakeGame {
    pub fn new(rng: &mut MtRand) -> SnakeGame {
        let mut game = SnakeGame {
            map: [[0; SNAKE_MAP_HEIGHT]; SNAKE_MAP_WIDTH],
            length: 0,
            last_dir: SnakeDir::North,
            paused_val: false,
            dead: false,
        };
        game.new_game(rng);
        game
    }

    pub fn fps(&self) -> i32 {
        7
    }

    pub fn paused(&self) -> bool {
        self.paused_val || self.dead
    }

    pub fn pause(&mut self) {
        self.paused_val = true;
    }

    pub fn unpause(&mut self) {
        self.paused_val = false;
    }

    pub fn escape_closes(&self) -> bool {
        !self.dead
    }

    /// The dialog title `UpdateTitle` maintains.
    pub fn title(&self) -> String {
        format!("Canary Map Editor Snake : {} segments", self.length)
    }

    pub fn new_game(&mut self, rng: &mut MtRand) {
        self.length = 3;
        self.last_dir = SnakeDir::North;
        self.unpause();
        self.dead = false;
        self.map = [[0; SNAKE_MAP_HEIGHT]; SNAKE_MAP_WIDTH];
        self.map[SNAKE_MAP_WIDTH / 2][SNAKE_MAP_HEIGHT / 2] = self.length;
        self.new_apple(rng);
    }

    /// `GameLoop`: keep going in the last direction.
    pub fn step(&mut self, rng: &mut MtRand) -> GameEvent {
        let dir = self.last_dir;
        self.move_snake(dir, rng)
    }

    pub fn on_key(&mut self, key: GameKey, rng: &mut MtRand) -> GameEvent {
        match key {
            GameKey::Space => {
                if self.paused() {
                    self.unpause();
                } else {
                    self.pause();
                }
                GameEvent::None
            }
            _ if self.dead => GameEvent::None,
            GameKey::Up => {
                self.unpause();
                self.move_snake(SnakeDir::North, rng)
            }
            GameKey::Down => {
                self.unpause();
                self.move_snake(SnakeDir::South, rng)
            }
            GameKey::Left => {
                self.unpause();
                self.move_snake(SnakeDir::West, rng)
            }
            GameKey::Right => {
                self.unpause();
                self.move_snake(SnakeDir::East, rng)
            }
        }
    }

    fn new_apple(&mut self, rng: &mut MtRand) {
        let possible = self.map.iter().flatten().any(|&cell| cell == 0);
        if possible {
            loop {
                let x = rng.random_range(0, SNAKE_MAP_WIDTH as i32 - 1) as usize;
                let y = rng.random_range(0, SNAKE_MAP_HEIGHT as i32 - 1) as usize;
                if self.map[x][y] == 0 {
                    self.map[x][y] = -1;
                    break;
                }
            }
        }
    }

    fn move_snake(&mut self, dir: SnakeDir, rng: &mut MtRand) -> GameEvent {
        let opposite = matches!(
            (self.last_dir, dir),
            (SnakeDir::North, SnakeDir::South)
                | (SnakeDir::South, SnakeDir::North)
                | (SnakeDir::West, SnakeDir::East)
                | (SnakeDir::East, SnakeDir::West)
        );
        if opposite {
            return GameEvent::None;
        }
        let (mut head_x, mut head_y) = (0, 0);
        for y in 0..SNAKE_MAP_HEIGHT {
            for x in 0..SNAKE_MAP_WIDTH {
                if self.map[x][y] == self.length {
                    head_x = x as i32;
                    head_y = y as i32;
                }
            }
        }
        let (nx, ny) = match dir {
            SnakeDir::North => (head_x, head_y - 1),
            SnakeDir::South => (head_x, head_y + 1),
            SnakeDir::West => (head_x - 1, head_y),
            SnakeDir::East => (head_x + 1, head_y),
        };
        // The original reads map[nx][ny] before its bounds check
        // (out-of-bounds read); the crash outcome is the same.
        let out_of_bounds =
            nx < 0 || ny < 0 || nx >= SNAKE_MAP_WIDTH as i32 || ny >= SNAKE_MAP_HEIGHT as i32;
        let event = if out_of_bounds || self.map[nx as usize][ny as usize] > 0 {
            self.dead = true;
            let event = GameEvent::GameOver(format!("You reached a length of {}!", self.length));
            self.new_game(rng);
            event
        } else {
            if self.map[nx as usize][ny as usize] == -1 {
                self.length += 1;
                // New apple before the head lands, as the original.
                self.new_apple(rng);
            } else {
                for column in &mut self.map {
                    for cell in column {
                        if *cell > 0 {
                            *cell -= 1;
                        }
                    }
                }
            }
            self.map[nx as usize][ny as usize] = self.length;
            GameEvent::None
        };
        // Assigned even after a crash restarted the game, so the
        // fresh snake keeps the crashing direction (original).
        self.last_dir = dir;
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tetris_cells(game: &TetrisGame) -> usize {
        game.block
            .iter()
            .flatten()
            .filter(|&&c| c != TetrisColor::None)
            .count()
    }

    #[test]
    fn tetris_spawns_four_cells_and_gravity_moves_down() {
        let mut rng = MtRand::seeded(42);
        let mut game = TetrisGame::new(&mut rng);
        assert_eq!(tetris_cells(&game), 4);
        assert_eq!(game.block_x, 5);
        assert_eq!(game.fps(), 3);
        assert_eq!(game.title(), "Canary Map Editor Tetris : 0 points  0 lines");
        let y = game.block_y;
        assert_eq!(game.step(&mut rng), GameEvent::None);
        assert_eq!(game.block_y, y + 1);
        assert!(game_tick_due(334, 3));
        assert!(!game_tick_due(333, 3));
    }

    #[test]
    fn tetris_freeze_clears_line_and_scores() {
        let mut rng = MtRand::seeded(7);
        let mut game = TetrisGame::new(&mut rng);
        // Bottom row full except the two cells a square will fill,
        // and a marker on the top row for the RemoveRow quirk.
        game.map = [[TetrisColor::None; TETRIS_MAP_HEIGHT]; TETRIS_MAP_WIDTH];
        for (x, column) in game.map.iter_mut().enumerate() {
            if x != 6 && x != 7 {
                column[19] = TetrisColor::Steel;
            }
        }
        game.map[0][0] = TetrisColor::Red;
        game.block = [[TetrisColor::None; 4]; 4];
        for (x, y) in [(1, 1), (1, 2), (2, 1), (2, 2)] {
            game.block[x][y] = TetrisColor::Blue;
        }
        game.block_x = 5;
        game.block_y = 17;
        // Down would put cells at y=20: freeze, clear row 19.
        assert_eq!(game.on_key(GameKey::Down, &mut rng), GameEvent::None);
        assert_eq!(game.lines, 1);
        assert_eq!(game.score, 10);
        assert_eq!(game.map[6][19], TetrisColor::Blue);
        assert_eq!(game.map[0][19], TetrisColor::None);
        // RemoveRow never clears row 0: the marker duplicated.
        assert_eq!(game.map[0][0], TetrisColor::Red);
        assert_eq!(game.map[0][1], TetrisColor::Red);
    }

    #[test]
    fn tetris_game_over_restarts_and_pause_toggles() {
        let mut rng = MtRand::seeded(9);
        let mut game = TetrisGame::new(&mut rng);
        game.score = 120;
        game.map[6][2] = TetrisColor::Steel;
        game.block = [[TetrisColor::None; 4]; 4];
        for (x, y) in [(1, 1), (1, 2), (2, 1), (2, 2)] {
            game.block[x][y] = TetrisColor::Blue;
        }
        game.block_x = 5;
        game.block_y = 0;
        assert_eq!(
            game.step(&mut rng),
            GameEvent::GameOver("You reached a score of 120!".to_owned())
        );
        assert_eq!(game.score, 0);
        assert!(game.map.iter().flatten().all(|&c| c == TetrisColor::None));
        assert!(!game.paused());
        game.on_key(GameKey::Space, &mut rng);
        assert!(game.paused());
        game.on_key(GameKey::Left, &mut rng);
        assert!(!game.paused());
    }

    #[test]
    fn tetris_rotation_collision_scan_stops_at_y_10() {
        let mut rng = MtRand::seeded(3);
        let mut game = TetrisGame::new(&mut rng);
        game.map = [[TetrisColor::None; TETRIS_MAP_HEIGHT]; TETRIS_MAP_WIDTH];
        // Tower in column 6; rotating puts cells across row block_y+1.
        game.block = [[TetrisColor::None; 4]; 4];
        game.block[1] = [TetrisColor::Red; 4];
        game.block_x = 5;
        game.block_y = 5;
        game.map[8][6] = TetrisColor::Steel;
        game.on_key(GameKey::Up, &mut rng);
        assert_eq!(
            game.block[1][0],
            TetrisColor::Red,
            "rotation vetoed above y=10"
        );
        // Same overlap below y=10: the swapped bounds never scan it.
        game.block_y = 12;
        game.map[8][13] = TetrisColor::Steel;
        game.on_key(GameKey::Up, &mut rng);
        assert_eq!(
            game.block[0][1],
            TetrisColor::Red,
            "rotation allowed below y=10"
        );
    }

    #[test]
    fn snake_moves_decays_eats_and_rejects_reverse() {
        let mut rng = MtRand::seeded(11);
        let mut game = SnakeGame::new(&mut rng);
        assert_eq!(game.length, 3);
        assert_eq!(game.map[10][10], 3);
        assert_eq!(game.map.iter().flatten().filter(|&&c| c == -1).count(), 1);
        assert_eq!(game.title(), "Canary Map Editor Snake : 3 segments");
        // Reverse of the initial northward heading is ignored.
        assert_eq!(game.on_key(GameKey::Down, &mut rng), GameEvent::None);
        assert_eq!(game.map[10][10], 3);
        assert_eq!(game.last_dir, SnakeDir::North);
        // Apple directly ahead: grows without decay, new apple.
        game.map = [[0; SNAKE_MAP_HEIGHT]; SNAKE_MAP_WIDTH];
        game.map[10][10] = 3;
        game.map[10][9] = -1;
        assert_eq!(game.step(&mut rng), GameEvent::None);
        assert_eq!(game.length, 4);
        assert_eq!(game.map[10][9], 4);
        assert_eq!(game.map[10][10], 3);
        assert_eq!(game.map.iter().flatten().filter(|&&c| c == -1).count(), 1);
        // Plain step decays every segment.
        game.map = [[0; SNAKE_MAP_HEIGHT]; SNAKE_MAP_WIDTH];
        game.length = 3;
        game.map[10][10] = 3;
        game.map[10][11] = 2;
        game.map[10][12] = 1;
        game.last_dir = SnakeDir::North;
        game.step(&mut rng);
        assert_eq!(game.map[10][9], 3);
        assert_eq!(game.map[10][10], 2);
        assert_eq!(game.map[10][12], 0);
    }

    #[test]
    fn snake_crash_restarts_keeping_crashing_direction() {
        let mut rng = MtRand::seeded(5);
        let mut game = SnakeGame::new(&mut rng);
        game.map = [[0; SNAKE_MAP_HEIGHT]; SNAKE_MAP_WIDTH];
        game.length = 5;
        game.map[19][10] = 5;
        game.last_dir = SnakeDir::East;
        assert_eq!(
            game.step(&mut rng),
            GameEvent::GameOver("You reached a length of 5!".to_owned())
        );
        assert_eq!(game.length, 3);
        assert_eq!(game.map[10][10], 3);
        assert_eq!(game.last_dir, SnakeDir::East);
        assert_eq!(snake_color(3, 3), (127, 0, 255));
        assert_eq!(snake_color(0, 3), (127, 255, 0));
    }
}
