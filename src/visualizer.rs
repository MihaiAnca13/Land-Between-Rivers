use crate::az::{AzAgent, AzConfig};
use crate::history::GameDump;
use crate::nn::Net;
use macroquad::{miniquad::conf::Icon, prelude::*};
use std::time::Instant;

use crate::game::{
    Action, Bitboard, Leader, MonumentType, Player, PlayerAction, Pos, TileType, Tiles, TnEGame, H,
    RIVER, W,
};
use crate::pos;

// The logical canvas is the Gameboy screen tripled (720x480). Every layout
// constant below is in these tripled units while the physical window is
// unchanged, so tiles still render 5x from their 12px source, and leader art
// can be drawn from a high-resolution sheet into the same cells.
const SCALE: f32 = 3.;

const CELL: f32 = 13. * SCALE;
const TILE_W: f32 = 12. * SCALE;
const TILE_H: f32 = 13. * SCALE;

// the top left corner of the grid
const LOGICAL_GRID_START_Y: f32 = 8. * SCALE;
const LOGICAL_GRID_START_X: f32 = 17. * SCALE;

// logical size of the screen
const LOGICAL_W: f32 = 240. * SCALE;
const LOGICAL_H: f32 = 160. * SCALE;

// draw the hand at the right side of the screen
const HAND_X: f32 = 226. * SCALE;
const HAND_Y: f32 = 10. * SCALE;

/// Scale from logical canvas units (720x480) to physical pixels.
///
/// The board occupies the window *above* the status bar, so vertical mapping is
/// measured against that region rather than the full window height. The window
/// is sized so both ratios match, keeping x and y at one scale.
fn physical_to_logical(v2: Vec2) -> Vec2 {
    Vec2 {
        x: v2.x * LOGICAL_W / screen_width(),
        y: v2.y * LOGICAL_H / (screen_height() - BAR_H),
    }
}

fn logical_to_physical(v2: Vec2) -> Vec2 {
    Vec2 {
        x: v2.x * screen_width() / LOGICAL_W,
        y: v2.y * (screen_height() - BAR_H) / LOGICAL_H,
    }
}

fn grid_to_logical(pos: Pos) -> Vec2 {
    Vec2 {
        x: LOGICAL_GRID_START_X + pos.y as f32 * CELL,
        y: LOGICAL_GRID_START_Y + pos.x as f32 * CELL,
    }
}

fn logical_to_grid(pos: Vec2) -> Pos {
    let y = (pos.x - LOGICAL_GRID_START_X) / CELL;
    let x = (pos.y - LOGICAL_GRID_START_Y) / CELL;
    Pos {
        x: x as u8,
        y: y as u8,
    }
}

// if mouse is in the one of the grid cells
fn in_tile(pos: Vec2, tile: Vec2) -> bool {
    pos.x >= tile.x && pos.x <= tile.x + TILE_W && pos.y >= tile.y && pos.y <= tile.y + TILE_W
}

/// The four seat marks on the leader pieces (rows of `assets/leaders.png`).
///
/// A mark is cosmetic: it only selects which art a seat's leaders are drawn
/// with, so the human may play any of the four without touching the rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SeatMark {
    Eye,
    Wings,
    Vase,
    Lion,
}

impl SeatMark {
    const ALL: [SeatMark; 4] = [
        SeatMark::Eye,
        SeatMark::Wings,
        SeatMark::Vase,
        SeatMark::Lion,
    ];

    fn row(self) -> usize {
        match self {
            SeatMark::Eye => 0,
            SeatMark::Wings => 1,
            SeatMark::Vase => 2,
            SeatMark::Lion => 3,
        }
    }

    fn name(self) -> &'static str {
        match self {
            SeatMark::Eye => "eye",
            SeatMark::Wings => "wings",
            SeatMark::Vase => "vase",
            SeatMark::Lion => "lion",
        }
    }
}

/// Which seat mark each chair uses.
///
/// The mark used to be fixed to the seat index, which is why changing it had
/// no effect. Keeping the mapping here (rather than in `TnEGame`) leaves the
/// engine, serialization and search untouched by a purely visual choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SeatMarks([SeatMark; 4]);

impl SeatMarks {
    fn identity() -> Self {
        Self(SeatMark::ALL)
    }

    /// Give `human_seat` the chosen mark and deal the rest to the other active
    /// seats in canonical order, so every seat still has a distinct mark.
    fn for_human(human_seat: Player, chosen: SeatMark, num_players: u8) -> Self {
        let mut marks = Self::identity();
        let Some(human) = human_seat.index() else {
            return marks;
        };
        let mut rest = SeatMark::ALL.iter().copied().filter(|m| *m != chosen);
        for i in 0..num_players as usize {
            if i == human {
                marks.0[i] = chosen;
            } else if let Some(mark) = rest.next() {
                marks.0[i] = mark;
            }
        }
        marks
    }

    fn of(self, player: Player) -> Option<SeatMark> {
        player.index().map(|i| self.0[i])
    }
}

// holds all the textures
pub struct Textures {
    unification: Texture2D,
    treasure: Texture2D,
    /// The 16 leader pieces, indexed `dynasty * 4 + colour`. Dynasty is the
    /// seat's mark (eye/wings/vase/lion); colour is the leader's type
    /// (blue/green/red/black). Drawn from a high-resolution sheet.
    leaders: Vec<Texture2D>,
    /// Which mark each seat draws; chosen by the human at start-up.
    marks: SeatMarks,
    t_red: Texture2D,
    t_blue: Texture2D,
    t_black: Texture2D,
    t_green: Texture2D,
    circle: Texture2D,
    warning: Texture2D,
    catastrophe: Texture2D,

    monument_red_blue: Texture2D,
    monument_red_green: Texture2D,
    monument_green_blue: Texture2D,
    monument_black_red: Texture2D,
    monument_black_green: Texture2D,
    monument_black_blue: Texture2D,
}

impl Textures {
    async fn new(marks: SeatMarks) -> Self {
        let tiles = load_texture("assets/tiles.png")
            .await
            .unwrap()
            .get_texture_data();
        macro_rules! tile_img {
            ($i:expr) => {{
                let t = Texture2D::from_image(&tiles.sub_image(Rect {
                    x: 96. * $i,
                    y: 0.,
                    w: 96.,
                    h: 104.,
                }));
                t.set_filter(FilterMode::Nearest);
                t
            }};
        }
        macro_rules! sheet_img {
            ($f:expr, $i:expr, $h:expr, $w:expr) => {{
                let t = Texture2D::from_image(&$f.sub_image(Rect {
                    x: $w * $i,
                    y: 0.,
                    w: $w,
                    h: $h,
                }));
                t.set_filter(FilterMode::Nearest);
                t
            }};
        }

        let unification = tile_img!(0.);
        let treasure = tile_img!(2.);
        let t_red = tile_img!(1.);
        let t_blue = tile_img!(3.);
        let t_black = tile_img!(4.);
        let t_green = tile_img!(5.);
        let catastrophe = tile_img!(6.);

        // Leaders come from a separate high-resolution sheet: 4 dynasties
        // (rows: eye, wings, vase, lion) by 4 leader colours (cols: blue,
        // green, red, black). See assets/leaders.png.
        let leader_img = load_texture("assets/leaders.png")
            .await
            .unwrap()
            .get_texture_data();
        let mut leaders = Vec::with_capacity(16);
        for row in 0..4u8 {
            for col in 0..4u8 {
                let t = Texture2D::from_image(&leader_img.sub_image(Rect {
                    x: 96. * col as f32,
                    y: 96. * row as f32,
                    w: 96.,
                    h: 96.,
                }));
                t.set_filter(FilterMode::Linear);
                leaders.push(t);
            }
        }

        let circle = load_texture("assets/circle.png").await.unwrap();
        circle.set_filter(FilterMode::Linear);
        let warning = load_texture("assets/warning.png").await.unwrap();
        warning.set_filter(FilterMode::Linear);

        let monuments = load_texture("assets/monuments.png")
            .await
            .unwrap()
            .get_texture_data();
        let monument_red_blue = sheet_img!(monuments, 0., 208., 208.);
        let monument_black_green = sheet_img!(monuments, 1., 208., 208.);
        let monument_black_blue = sheet_img!(monuments, 2., 208., 208.);
        let monument_black_red = sheet_img!(monuments, 3., 208., 208.);
        let monument_green_blue = sheet_img!(monuments, 4., 208., 208.);
        let monument_red_green = sheet_img!(monuments, 5., 208., 208.);

        Self {
            monument_red_blue,
            monument_black_blue,
            monument_black_green,
            monument_black_red,
            monument_green_blue,
            monument_red_green,

            unification,
            treasure,
            leaders,
            marks,
            t_red,
            t_blue,
            t_black,
            t_green,
            circle,
            warning,
            catastrophe,
        }
    }

    /// The leader piece for a seat's mark in a given colour, or `None` for an
    /// empty seat / empty leader. The mark is the row and the colour the
    /// column of `assets/leaders.png`.
    fn leader_texture(&self, leader: Leader, player: Player) -> Option<Texture2D> {
        self.mark_texture(self.marks.of(player)?, leader)
    }

    /// The leader art for an explicit mark, independent of the seat mapping.
    /// Used by the start-up icon picker to show all four choices.
    fn mark_texture(&self, mark: SeatMark, leader: Leader) -> Option<Texture2D> {
        let colour = match leader {
            Leader::Blue => 0,
            Leader::Green => 1,
            Leader::Red => 2,
            Leader::Black => 3,
            Leader::None => return None,
        };
        self.leaders.get(mark.row() * 4 + colour).copied()
    }

    fn draw_leader_logical(&self, leader: Leader, player: Player, pos: Vec2) {
        if let Some(t) = self.leader_texture(leader, player) {
            self.draw_leader_at_logical(t, pos);
        }
    }

    /// Leaders are square disks, centred in the (taller) cell.
    fn draw_leader_at_logical(&self, texture: Texture2D, pos: Vec2) {
        let pos = logical_to_physical(
            pos - Vec2 {
                x: 0.,
                y: SCALE * 0.5,
            },
        );
        let size = logical_to_physical(Vec2 {
            x: TILE_W,
            y: TILE_W,
        });
        draw_texture_ex(
            texture,
            pos.x,
            pos.y,
            WHITE,
            DrawTextureParams {
                dest_size: Some(size),
                ..Default::default()
            },
        )
    }

    fn draw_leader_at_grid(&self, leader: Leader, player: Player, pos: Pos) {
        if let Some(t) = self.leader_texture(leader, player) {
            self.draw_leader_at_logical(t, grid_to_logical(pos));
        }
    }

    fn draw_tile_logical(&self, tile_type: TileType, pos: Vec2) {
        let texture = match tile_type {
            TileType::Red => Some(self.t_red),
            TileType::Blue => Some(self.t_blue),
            TileType::Black => Some(self.t_black),
            TileType::Green => Some(self.t_green),
            _ => None,
        };
        if let Some(t) = texture {
            self.draw_texture_at_logical(t, pos)
        }
    }

    fn draw_texture_at_logical(&self, texture: Texture2D, pos: Vec2) {
        let pos = logical_to_physical(pos - Vec2 { x: 0., y: SCALE });
        let size = logical_to_physical(Vec2 {
            x: TILE_W,
            y: TILE_H,
        });
        draw_texture_ex(
            texture,
            pos.x,
            pos.y,
            WHITE,
            DrawTextureParams {
                dest_size: Some(size),
                ..Default::default()
            },
        )
    }

    fn draw_texture_at_grid(&self, texture: Texture2D, pos: Pos) {
        let pos = logical_to_physical(grid_to_logical(pos) - Vec2 { x: 0., y: SCALE });
        let size = logical_to_physical(Vec2 {
            x: TILE_W,
            y: TILE_H,
        });
        draw_texture_ex(
            texture,
            pos.x,
            pos.y,
            WHITE,
            DrawTextureParams {
                dest_size: Some(size.into()),
                ..Default::default()
            },
        )
    }

    fn monument_texture(&self, m: MonumentType) -> Texture2D {
        match m {
            MonumentType::RedBlue => self.monument_red_blue,
            MonumentType::BlackGreen => self.monument_black_green,
            MonumentType::BlackBlue => self.monument_black_blue,
            MonumentType::BlackRed => self.monument_black_red,
            MonumentType::GreenBlue => self.monument_green_blue,
            MonumentType::RedGreen => self.monument_red_green,
        }
    }

    /// The tile / monument / treasure art on a square, without any leader.
    fn draw_tile(&self, game: &TnEGame, pos: Pos) {
        if game.board.get_monument(pos) {
            let Some(m) = game.monuments.iter().find(|m| m.pos_top_left == pos) else {
                return;
            };
            let texture = match m.monument_type {
                MonumentType::RedBlue => self.monument_red_blue,
                MonumentType::BlackGreen => self.monument_black_green,
                MonumentType::BlackBlue => self.monument_black_blue,
                MonumentType::BlackRed => self.monument_black_red,
                MonumentType::GreenBlue => self.monument_green_blue,
                MonumentType::RedGreen => self.monument_red_green,
            };

            let pos = logical_to_physical(grid_to_logical(pos) - Vec2 { x: 0., y: SCALE });
            let size = logical_to_physical(Vec2 {
                x: 25. * SCALE,
                y: 24. * SCALE,
            });
            draw_texture_ex(
                texture,
                pos.x,
                pos.y,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(size.into()),
                    ..Default::default()
                },
            );
            return;
        }
        if game.board.get_catastrophe(pos) {
            self.draw_texture_at_grid(self.catastrophe, pos);
            return;
        }
        let tile = if game.board.get_treasure(pos) {
            Some(self.treasure)
        } else {
            match game.board.get_tile_type(pos) {
                TileType::Red => Some(self.t_red),
                TileType::Blue => Some(self.t_blue),
                TileType::Black => Some(self.t_black),
                TileType::Green => Some(self.t_green),
                _ => None,
            }
        };
        if let Some(t) = tile {
            self.draw_texture_at_grid(t, pos);
        }
    }

    /// The leader standing on a square, if any.
    ///
    /// Drawn separately from the tiles so the conflict warning can sit between
    /// the two: the warning tile is opaque (it replaces the square's colour), so
    /// it must go *under* the piece, while the war ring goes *over* it.
    fn draw_leader(&self, game: &TnEGame, pos: Pos) {
        if game.board.get_leader(pos) != Leader::None {
            self.draw_leader_at_grid(game.board.get_leader(pos), game.board.get_player(pos), pos);
        }
    }
}

/// The board background is 240x160, the original Gameboy canvas: a grid of
/// 13px cells with one pixel of red rule between them, taken from
/// `assets/map.png`.
///
/// That file bakes the rulebook river and its temple icons into the pixels, so
/// drawing a generated board on top of it showed the rulebook river under the
/// new temples. Any board other than the rulebook one is therefore painted from
/// its own river bitboard.
/// The board art is authored at 8x the 240x160 map space. Keeping it at that
/// resolution makes the default board crisp when the window scales it up.
const MAP_SCALE: usize = 8;
const BG_W: usize = 240 * MAP_SCALE;
const BG_H: usize = 160 * MAP_SCALE;
/// Top-left corner of the grid rule inside the background.
const GRID_X: usize = 17 * MAP_SCALE;
const GRID_Y: usize = 8 * MAP_SCALE;
const GRID_CELL: usize = 13 * MAP_SCALE;

const BG_COLOR: (u8, u8, u8) = (217, 160, 102);
const LAND_COLOR: (u8, u8, u8) = (226, 169, 111);
const GRID_COLOR: (u8, u8, u8) = (172, 50, 50);
const WATER_COLOR: (u8, u8, u8) = (63, 63, 116);
const WATER_EDGE: (u8, u8, u8) = (34, 32, 52);

fn rgb(c: (u8, u8, u8)) -> Color {
    Color::from_rgba(c.0, c.1, c.2, 255)
}

/// Paint a board background for `river` on a `width` x `height` board, or
/// `None` when the shipped rulebook art already matches the layout.
fn board_image(base: &Image, river: &Bitboard, width: u8, height: u8) -> Option<Image> {
    let w = width as usize;
    let h = height as usize;
    if w == W && h == H && *river == *RIVER {
        return None;
    }

    let mut img = Image::gen_image_color(BG_W as u16, BG_H as u16, rgb(BG_COLOR));

    // Column letters and row numbers live in the margins of the shipped art.
    // Copy the ones this board uses; the rest stay blank.
    for j in 0..w {
        for y in 0..GRID_Y {
            for x in 0..GRID_CELL {
                let px = (GRID_X + 1 + j * GRID_CELL + x) as u32;
                img.set_pixel(px, y as u32, base.get_pixel(px, y as u32));
            }
        }
    }
    for i in 0..h {
        for y in 0..GRID_CELL {
            let py = (GRID_Y + 1 + i * GRID_CELL + y) as u32;
            for x in 0..GRID_X {
                img.set_pixel(x as u32, py, base.get_pixel(x as u32, py));
            }
        }
    }

    let grid_w = w * GRID_CELL;
    let grid_h = h * GRID_CELL;
    for y in 0..=grid_h {
        for x in 0..=grid_w {
            img.set_pixel((GRID_X + x) as u32, (GRID_Y + y) as u32, rgb(LAND_COLOR));
        }
    }
    for j in 0..=w {
        for y in 0..=grid_h {
            img.set_pixel(
                (GRID_X + j * GRID_CELL) as u32,
                (GRID_Y + y) as u32,
                rgb(GRID_COLOR),
            );
        }
    }
    for i in 0..=h {
        for x in 0..=grid_w {
            img.set_pixel(
                (GRID_X + x) as u32,
                (GRID_Y + i * GRID_CELL) as u32,
                rgb(GRID_COLOR),
            );
        }
    }

    let is_water = |i: i32, j: i32| -> bool {
        i >= 0
            && j >= 0
            && (i as usize) < h
            && (j as usize) < w
            && river.get(pos!(i as u8, j as u8))
    };

    for i in 0..h {
        for j in 0..w {
            if !river.get(pos!(i as u8, j as u8)) {
                continue;
            }
            let x0 = GRID_X + j * GRID_CELL;
            let y0 = GRID_Y + i * GRID_CELL;
            // Paint over the rules too, so neighbouring water cells join up.
            for dy in 0..=GRID_CELL {
                for dx in 0..=GRID_CELL {
                    let px = (x0 + dx).min(GRID_X + grid_w);
                    let py = (y0 + dy).min(GRID_Y + grid_h);
                    img.set_pixel(px as u32, py as u32, rgb(WATER_COLOR));
                }
            }
        }
    }

    // A dark rim where the water meets land, like the hand-drawn rulebook
    // river. A bank on the board edge stays open so the river runs off it.
    for i in 0..h {
        for j in 0..w {
            if !river.get(pos!(i as u8, j as u8)) {
                continue;
            }
            let x0 = GRID_X + j * GRID_CELL;
            let y0 = GRID_Y + i * GRID_CELL;
            let (ii, jj) = (i as i32, j as i32);
            let edge = rgb(WATER_EDGE);
            if ii > 0 && !is_water(ii - 1, jj) {
                for dx in 0..=GRID_CELL {
                    img.set_pixel((x0 + dx) as u32, y0 as u32, edge);
                }
            }
            if (i + 1) < h && !is_water(ii + 1, jj) {
                for dx in 0..=GRID_CELL {
                    img.set_pixel((x0 + dx) as u32, (y0 + GRID_CELL) as u32, edge);
                }
            }
            if jj > 0 && !is_water(ii, jj - 1) {
                for dy in 0..=GRID_CELL {
                    img.set_pixel(x0 as u32, (y0 + dy) as u32, edge);
                }
            }
            if (j + 1) < w && !is_water(ii, jj + 1) {
                for dy in 0..=GRID_CELL {
                    img.set_pixel((x0 + GRID_CELL) as u32, (y0 + dy) as u32, edge);
                }
            }
        }
    }

    Some(img)
}

/// The board background for a layout: the hand-drawn rulebook art, or a
/// background painted from the river bitboard.
fn board_texture(base: &Image, river: &Bitboard, width: u8, height: u8) -> Texture2D {
    let img = board_image(base, river, width, height);
    Texture2D::from_image(img.as_ref().unwrap_or(base))
}

struct GameUIState {
    textures: Textures,
    selected: Option<Result<TileType, Leader>>,
    map: Texture2D,
    /// The shipped board art, kept so the background can be repainted when the
    /// player picks another map.
    map_base: Image,
    /// The human's chair, or `None` for self-play and history viewing.
    human_seat: Player,
    /// The name typed on the setup screen (empty means "you").
    human_name: String,
    /// Whether other seats' cube lines and the active player's hand are shown.
    /// Off by default so a human cannot read an opponent's tiles or scores.
    show_opponents: bool,
}

impl GameUIState {
    async fn new(game: &TnEGame) -> Self {
        let textures = Textures::new(SeatMarks::identity()).await;
        let map_base = load_texture("assets/map.png")
            .await
            .unwrap()
            .get_texture_data();
        let map = board_texture(
            &map_base,
            &game.board.river,
            game.board.width,
            game.board.height,
        );
        map.set_filter(FilterMode::Nearest);
        Self {
            textures,
            map,
            map_base,
            selected: None,
            human_seat: Player::None,
            human_name: String::new(),
            show_opponents: false,
        }
    }

    /// Repaint the board background for another layout.
    fn set_board(&mut self, river: &Bitboard, width: u8, height: u8) {
        let map = board_texture(&self.map_base, river, width, height);
        map.set_filter(FilterMode::Nearest);
        self.map = map;
    }

    /// Whether hidden seats' information may be drawn. Self-play and history
    /// have no hidden side, so they always show everything.
    fn opponents_visible(&self) -> bool {
        self.human_seat == Player::None || self.show_opponents
    }

    fn get_hand(
        &self,
        game: &TnEGame,
        include_tiles: bool,
    ) -> Vec<(Result<TileType, Leader>, Vec2)> {
        let mut ret = vec![];
        let player = game.players.get(game.next_player());
        let hand = player.hand_to_vec();
        let mut i = 0;
        if include_tiles {
            for t in hand.iter() {
                let pos = vec2(HAND_X, HAND_Y + i as f32 * (TILE_H + 2. * SCALE));
                ret.push((Ok(*t), pos));
                i += 1;
            }
        }
        // Off-board leaders stay visible even when the seat's tiles are hidden:
        // they are public information and are needed to plan a turn.
        for leader in [Leader::Red, Leader::Blue, Leader::Green, Leader::Black].iter() {
            if player.get_leader(*leader).is_none() {
                let pos = vec2(HAND_X, HAND_Y + i as f32 * (TILE_H + 2. * SCALE));
                ret.push((Err(*leader), pos));
                i += 1;
            }
        }

        ret
    }

    fn draw_hand(&self, game: &TnEGame) {
        let owner = game.next_player();
        // Hide an opponent's tiles while it is their turn, unless the player
        // asked to see other seats' hands. Their off-board leaders stay.
        let show_tiles = self.opponents_visible() || owner == self.human_seat;
        for (ty, pos) in self.get_hand(game, show_tiles) {
            match ty {
                Result::Ok(t) => self.textures.draw_tile_logical(t, pos),
                Result::Err(l) => self.textures.draw_leader_logical(l, owner, pos),
            }
        }
    }

    fn draw_map(&self) {
        // draw the map
        draw_texture_ex(
            self.map,
            0.,
            0.,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(screen_width(), screen_height() - BAR_H)),
                ..Default::default()
            },
        );
    }

    fn draw(&self, game: &TnEGame) {
        self.draw_map();

        // draw unification tile (under the pieces)
        if let Some(unification_tile_pos) = game
            .external_conflict
            .as_ref()
            .map(|i| i.unification_tile_pos)
        {
            self.textures
                .draw_texture_at_grid(self.textures.unification, unification_tile_pos);
        }

        // draw the tiles (no leaders yet)
        for x in 0..H {
            for y in 0..W {
                self.textures.draw_tile(game, pos!(x as u8, y as u8));
            }
        }

        // Internal-conflict warnings sit between the tiles and the pieces: the
        // warning is an opaque tile that replaces the square's colour, so it
        // must be drawn over the tile but under the leader standing on it.
        if let Some(conflict) = game.internal_conflict.as_ref() {
            self.textures
                .draw_texture_at_grid(self.textures.warning, conflict.attacker_pos);
            self.textures
                .draw_texture_at_grid(self.textures.warning, conflict.defender_pos);
        }

        // draw the leaders on top of the tiles and warnings
        for x in 0..H {
            for y in 0..W {
                self.textures.draw_leader(game, pos!(x as u8, y as u8));
            }
        }

        // draw external conflict, a ring around leaders
        //
        // Every leader in every live conflict is circled, not just the active
        // player's. A war is between two *other* seats often enough — the active
        // player places the joining tile — and circling only the seated
        // player's leaders made those conflicts invisible on the board. The ring
        // goes over the pieces: the leader disks are opaque, so a ring drawn
        // first would be hidden.
        for pos in conflict_leader_positions(game) {
            self.textures
                .draw_texture_at_grid(self.textures.circle, pos);
        }

        // if we can take treasure, draw treasure tiles
        if let PlayerAction::TakeTreasure(ts) = game.next_action() {
            for t in ts {
                self.textures
                    .draw_texture_at_grid(self.textures.treasure, t);
            }
        }

        // Ring the leader being moved, so its source square reads as picked up
        // rather than as a second copy of the piece following the cursor.
        if let Some(Err(leader)) = self.selected {
            if let Some(from) = game.players.get(game.next_player()).get_leader(leader) {
                let p = logical_to_physical(grid_to_logical(from) - Vec2 { x: 0., y: SCALE });
                let size = logical_to_physical(Vec2 {
                    x: TILE_W,
                    y: TILE_H,
                });
                draw_rectangle_lines(p.x, p.y, size.x, size.y, 2.0, YELLOW);
            }
        }

        self.draw_hand(game);
        draw_bag_count(game);
    }

    /// The monument choice, drawn as a row of the actual monument tiles.
    ///
    /// The decision was previously a number key against a two-letter label
    /// ("K+B") with no picture, which is unreadable even for a player who knows
    /// the six monuments — there is no reference on the board for a monument
    /// that has not been built. This shows the artwork for each option, the
    /// number that selects it, and its colours.
    fn draw_monument_choice(&self, game: &TnEGame) {
        let options = monument_options(game);
        if options.is_empty() {
            return;
        }
        let sw = screen_width();
        let sh = screen_height();
        let h = MONUMENT_PANEL_H;
        let top = sh - BAR_H - h;
        draw_rectangle(0.0, top, sw, h, Color::new(0.10, 0.07, 0.05, 0.95));
        draw_line(0.0, top, sw, top, 1.5, Color::new(0.85, 0.72, 0.35, 0.9));
        draw_text(
            "2x2 formed — press a number to build, or N to decline",
            12.0,
            top + 16.0,
            15.0,
            YELLOW,
        );

        let cell_w = (sw - 24.0) / options.len() as f32;
        let size = h - 28.0;
        for (i, (label, m)) in options.iter().enumerate() {
            let x = 12.0 + i as f32 * cell_w;
            let tex = self.textures.monument_texture(*m);
            draw_texture_ex(
                tex,
                x,
                top + 22.0,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(size, size)),
                    ..Default::default()
                },
            );
            draw_text(label, x + size + 6.0, top + 22.0 + size * 0.7, 15.0, WHITE);
        }
    }
}

async fn run_history(history: Vec<TnEGame>) {
    let ui = GameUIState::new(&history[0]).await;
    let mut i = history.len() - 1;
    loop {
        let game = &history[i];
        if is_key_pressed(KeyCode::Right) {
            i = (i + 1).min(history.len() - 1);
        } else if is_key_pressed(KeyCode::Left) {
            i = i.saturating_sub(1);
        }

        ui.draw(game);

        next_frame().await;
    }
}

/// Start-up setup: the human's name and player icon.
///
/// The mark is the emblem on every leader of a seat (eye/wings/vase/lion).
/// It used to be fixed to the seat index, so there was no way to pick one.
/// Typed name text owns the character keys, so the icon is chosen with the
/// arrow keys or a click rather than numbered.
async fn player_setup(
    ui: &mut GameUIState,
    human_seat: Player,
    num_players: u8,
    finish_round: bool,
    current_map: &str,
) -> (String, bool, usize) {
    let maps = crate::maps::builtin_maps();
    let mut map_idx = maps.iter().position(|m| m.name == current_map).unwrap_or(0);
    let mut shown_map = map_idx;
    let default = human_seat
        .index()
        .map(|i| SeatMark::ALL[i])
        .unwrap_or(SeatMark::Eye);
    let mut chosen = default;
    let mut name = String::new();
    let mut finish_round = finish_round;
    let max_name = 16;

    loop {
        clear_background(LIGHTGRAY);
        ui.draw_map();
        let sw = screen_width();
        let sh = screen_height();
        let (mx, my) = mouse_position();
        draw_rectangle(0., 0., sw, sh, Color::new(0.05, 0.04, 0.03, 0.72));

        let title = "PLAYER SETUP";
        let tw = measure_text(title, None, 26, 1.0).width;
        draw_text(title, (sw - tw) / 2., 70., 26., YELLOW);

        // Name field.
        let box_w = 320.;
        let box_h = 40.;
        let box_x = (sw - box_w) / 2.;
        let box_y = 105.;
        draw_rectangle_lines(
            box_x,
            box_y,
            box_w,
            box_h,
            2.,
            Color::new(0.85, 0.72, 0.35, 0.9),
        );
        let cursor = if get_time() % 1.0 < 0.5 { "|" } else { " " };
        let (shown, shown_colour) = if name.is_empty() {
            (format!("name{cursor}"), LIGHTGRAY)
        } else {
            (format!("{name}{cursor}"), WHITE)
        };
        draw_text(&shown, box_x + 10., box_y + 27., 20., shown_colour);
        if name.is_empty() {
            draw_text(
                "(empty = you)",
                box_x + box_w + 12.,
                box_y + 27.,
                14.,
                LIGHTGRAY,
            );
        }

        // Icon choices: arrows or a click.
        let icon = 80.;
        let slot = 110.;
        let x0 = (sw - slot * SeatMark::ALL.len() as f32) / 2.;
        let y = 190.;
        for (i, mark) in SeatMark::ALL.iter().enumerate() {
            let x = x0 + slot * i as f32;
            let selected = *mark == chosen;
            if selected {
                draw_rectangle_lines(x - 5., y - 5., icon + 10., icon + 10., 3., YELLOW);
            }
            if let Some(t) = ui.textures.mark_texture(*mark, Leader::Blue) {
                draw_texture_ex(
                    t,
                    x,
                    y,
                    WHITE,
                    DrawTextureParams {
                        dest_size: Some(vec2(icon, icon)),
                        ..Default::default()
                    },
                );
            }
            let label = mark.name();
            let lw = measure_text(label, None, 20, 1.0).width;
            draw_text(
                label,
                x + (icon - lw) / 2.,
                y + icon + 26.,
                20.,
                if selected { YELLOW } else { WHITE },
            );
            if is_mouse_button_pressed(MouseButton::Left)
                && mx >= x
                && mx <= x + icon
                && my >= y
                && my <= y + icon
            {
                chosen = *mark;
            }
        }

        // Map picker.
        let map_label = "MAP";
        let lw = measure_text(map_label, None, 18, 1.0).width;
        let mut total = lw + 18.0;
        for m in &maps {
            total += measure_text(&m.name, None, 20, 1.0).width + 30.0;
        }
        let mut mx0 = (sw - total) / 2.;
        let map_y = 382.;
        draw_text(map_label, mx0, map_y + 18., 18., LIGHTGRAY);
        mx0 += lw + 18.0;
        for (i, m) in maps.iter().enumerate() {
            let tw = measure_text(&m.name, None, 20, 1.0).width;
            let selected = i == map_idx;
            if selected {
                draw_rectangle(
                    mx0 - 8.,
                    map_y - 4.,
                    tw + 16.,
                    32.,
                    Color::new(0.85, 0.72, 0.35, 0.22),
                );
            }
            draw_text(
                &m.name,
                mx0,
                map_y + 18.,
                20.,
                if selected { YELLOW } else { WHITE },
            );
            if is_mouse_button_pressed(MouseButton::Left)
                && mx >= mx0 - 8.
                && mx <= mx0 + tw + 8.
                && my >= map_y - 6.
                && my <= map_y + 30.
            {
                map_idx = i;
            }
            mx0 += tw + 30.0;
        }
        if map_idx != shown_map {
            shown_map = map_idx;
            let m = &maps[map_idx];
            ui.set_board(&m.river, m.width, m.height);
        }
        let picked = &maps[map_idx];
        draw_text(
            &format!(
                "{}x{}  ·  {} temples  ·  {} leader slots",
                picked.width,
                picked.height,
                picked.geometry().temple_count,
                picked.geometry().leader_slots
            ),
            (sw - 360.) / 2.,
            map_y + 52.,
            15.,
            LIGHTGRAY,
        );

        // End-rule checkbox: play the current round out when the bag runs dry
        // instead of stopping mid-round.
        let cb = 24.;
        let cb_x = (sw - 520.) / 2.;
        let cb_y = 332.;
        draw_rectangle_lines(cb_x, cb_y, cb, cb, 2., Color::new(0.85, 0.72, 0.35, 0.9));
        if finish_round {
            draw_rectangle(cb_x + 4., cb_y + 4., cb - 8., cb - 8., YELLOW);
        }
        draw_text(
            "Finish the round when the bag runs out",
            cb_x + cb + 12.,
            cb_y + 19.,
            18.,
            WHITE,
        );
        if is_mouse_button_pressed(MouseButton::Left)
            && mx >= cb_x - 4.
            && mx <= cb_x + 520.
            && my >= cb_y - 4.
            && my <= cb_y + cb + 4.
        {
            finish_round = !finish_round;
        }

        let prompt = "type your name  ·  ←/→ or click an icon  ·  ENTER to start";
        let pw = measure_text(prompt, None, 18, 1.0).width;
        draw_text(prompt, (sw - pw) / 2., sh - 90., 18., LIGHTGRAY);

        // Typed characters belong to the name; `get_char_pressed` is a stack,
        // so reverse a batch to keep the typing order. Some X11/Wayland setups
        // report Backspace as the control characters 0x08/0x7f rather than a
        // key code, so those must erase too — otherwise Backspace types nothing
        // and deletes nothing.
        let mut typed = Vec::new();
        while let Some(c) = get_char_pressed() {
            typed.push(c);
        }
        let mut erased = false;
        for c in typed.into_iter().rev() {
            match c {
                '\u{8}' | '\u{7f}' => {
                    name.pop();
                    erased = true;
                }
                _ if !c.is_control() && name.chars().count() < max_name => name.push(c),
                _ => {}
            }
        }
        if !erased && (is_key_pressed(KeyCode::Backspace) || is_key_pressed(KeyCode::Delete)) {
            name.pop();
        }
        if is_key_pressed(KeyCode::Left) {
            chosen = SeatMark::ALL[(chosen.row() + 3) % 4];
        }
        if is_key_pressed(KeyCode::Right) {
            chosen = SeatMark::ALL[(chosen.row() + 1) % 4];
        }
        if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
            break;
        }
        next_frame().await;
    }

    ui.textures.marks = SeatMarks::for_human(human_seat, chosen, num_players);
    (name.trim().to_string(), finish_round, map_idx)
}

async fn run(
    mut game: TnEGame,
    self_play: bool,
    human_seat: Player,
    cfg: AzConfig,
    net: Option<Net>,
    seed: u64,
    map_name: String,
) {
    let mut ui = GameUIState::new(&game).await;
    ui.human_seat = human_seat;
    if !self_play {
        let (name, finish_round, map_idx) = player_setup(
            &mut ui,
            human_seat,
            game.num_players,
            game.finish_round,
            &map_name,
        )
        .await;
        ui.human_name = name;
        let np = game.num_players;
        game = crate::maps::builtin_maps()[map_idx].start_game(np, seed);
        game.finish_round = finish_round;
        ui.set_board(&game.board.river, game.board.width, game.board.height);
        let mark = ui
            .textures
            .marks
            .of(human_seat)
            .map(|m| m.name())
            .unwrap_or("?");
        println!("you are {} ({mark})", human_label(&ui.human_name));
    }
    // One agent per seat. Each keeps its own retained subtree, which survives
    // between the two actions of a seat's own turn and is discarded when an
    // opponent moves — exactly when it describes a position that no longer
    // exists.
    let num_players = game.num_players;
    let mut agents: Vec<AzAgent> = (0..num_players)
        .map(|i| AzAgent::new(cfg, net.clone(), 0x5EED ^ (i as u64 * 0x9E37_79B9)))
        .collect();
    let label = if net_is_some(&agents) {
        "network + hand-written evaluator"
    } else {
        "hand-written evaluator only (no weights loaded)"
    };
    println!("opponents: {label}, {} sims/move", cfg.sims);

    // Undo: the states before each completed human turn, so a misclick can be
    // taken back without restarting. Snapshots are taken at the *start* of a
    // human turn (not before an AI move), so pressing U rewinds the human's own
    // decisions and the opponent does not simply replay the move that was undone.
    let mut undo: Vec<TnEGame> = Vec::new();
    let mut turn_open = false;
    let mut pending: Option<Instant> = None;
    // A war's tile commitment is chosen, not committed on the keypress: digits
    // set this pending count, Enter confirms it. Without the pause a mistyped
    // digit was irreversible, and a war is decided by exactly this number.
    let mut pending_support: Option<u8> = None;
    // Tile swap (rulebook L89-90) has no board target, so it needs its own mode:
    // pick how many of each colour to discard, then confirm.
    let mut swap_mode = false;
    let mut swap_counts = Tiles {
        red: 0,
        black: 0,
        green: 0,
        blue: 0,
    };
    // Catastrophe placement is the one action with no selectable hand piece:
    // the hand column is already full at six tiles plus four leaders, so the
    // mode itself is the selection. C arms it, a click on a legal square fires
    // it, Esc disarms.
    let mut catastrophe_mode = false;
    // Move counter for limiting self-play games
    let mut move_count = 0;
    const MAX_MOVES: usize = 20;

    loop {
        let mouse_logical = mouse_position_logical();
        clear_background(LIGHTGRAY);

        ui.draw(&game);

        // The game is over: the board freezes and the result stays up until
        // the player quits, rather than the window vanishing on the last move.
        if game.state.is_empty() {
            draw_end_screen(&game, &ui);
            next_frame().await;
            if is_key_pressed(KeyCode::Q) || is_key_pressed(KeyCode::Escape) {
                return;
            }
            if is_key_pressed(KeyCode::S) {
                screenshot("gameover.png");
            }
            continue;
        }

        // Show/hide other seats' cube lines and the active player's hand.
        // This is the on-screen button in the status bar as well as the H key.
        if !self_play && toggle_opponents_clicked() {
            ui.show_opponents = !ui.show_opponents;
        }
        if !self_play && is_key_pressed(KeyCode::H) {
            ui.show_opponents = !ui.show_opponents;
        }

        // Input is dispatched on the game's own pending action, because at any
        // moment exactly one sub-state is waiting and each wants a different
        // kind of answer. That is why the number keys are overloaded: they mean
        // "tiles committed" in a war, "which monument" when a 2x2 has formed,
        // and nothing otherwise.
        let human_turn = !self_play && game.next_player() == human_seat;
        // A whole turn, war included. `next_player` visits every seat that
        // answers a conflict, so keying the snapshot on it would take several
        // per turn; `turn_player` stays on the seat that owns the turn.
        let my_turn = !self_play && game.turn_player() == human_seat;

        // One snapshot per human turn, taken as the turn opens. The turn may
        // span several sub-actions (war steps, monument, treasure), which is why
        // this keys off the transition rather than every process() call.
        if my_turn {
            if !turn_open {
                undo.push(game.clone());
                turn_open = true;
            }
        } else {
            turn_open = false;
        }

        // Decisions that only belong to one sub-state are cleared when the game
        // moves on, so a stale count cannot be carried into the next war.
        if !matches!(game.next_action(), PlayerAction::AddSupport(_)) {
            pending_support = None;
        }
        if swap_mode && !matches!(game.next_action(), PlayerAction::Normal) {
            swap_mode = false;
            swap_counts = Tiles {
                red: 0,
                black: 0,
                green: 0,
                blue: 0,
            };
        }
        // A catastrophe is a normal-turn action: leaving Normal, or the turn
        // moving on, must not leave the mode armed waiting for someone's click.
        if !human_turn || !matches!(game.next_action(), PlayerAction::Normal) {
            catastrophe_mode = false;
        }

        if human_turn {
            match game.next_action() {
                PlayerAction::SelectLeader { .. } => {
                    // War: the active player chooses which colour resolves
                    // first (L66-67). That is a choice of colour, not of
                    // piece, and the chooser may own no leader in the war at
                    // all — a tile joining two other seats' kingdoms makes
                    // *them* fight. So the click targets are the conflicts'
                    // own leader squares, both sides; looking the colour up
                    // among the chooser's pieces (as this did) left those
                    // wars with nothing clickable and the game stuck.
                    let clickable = war_selectable_leaders(&game);
                    for (leader, pos) in clickable {
                        if is_mouse_button_pressed(MouseButton::Left)
                            && in_tile(mouse_logical, grid_to_logical(pos))
                        {
                            process(&mut game, Action::WarSelectLeader(leader));
                            break;
                        }
                    }
                }

                PlayerAction::AddSupport(colour) => {
                    // A war: choose how many tiles of `colour` to commit, then
                    // confirm. Digits set the pending count (0 is legal); Enter
                    // commits it. A digit on its own used to commit instantly,
                    // so there was no way to correct a mistyped number in the
                    // one decision a war is decided by.
                    let have = game.players.get(game.next_player()).get_hand(colour);
                    if let Some(n) = digit_pressed() {
                        pending_support = Some(n.min(have));
                    }
                    // Confirm with Enter (main or keypad) or Space. A bare digit
                    // only selects the count, so it can be revised; the centred
                    // banner says so, because otherwise the keys look dead.
                    if is_key_pressed(KeyCode::Enter)
                        || is_key_pressed(KeyCode::KpEnter)
                        || is_key_pressed(KeyCode::Space)
                    {
                        process(&mut game, Action::AddSupport(pending_support.unwrap_or(0)));
                        pending_support = None;
                    }
                }

                PlayerAction::BuildMonument(_, avail) => {
                    // A 2x2 of one colour has formed: build one of the available
                    // monuments, or decline.
                    if let Some(n) = digit_pressed() {
                        if n >= 1 && (n as usize) <= avail.len() {
                            process(&mut game, Action::BuildMonument(avail[n as usize - 1]));
                        }
                    }
                    if is_key_pressed(KeyCode::N) {
                        process(&mut game, Action::DeclineMonument);
                    }
                }

                PlayerAction::TakeTreasure(ts) => {
                    for t in ts {
                        if logical_to_grid(mouse_logical) == t
                            && is_mouse_button_pressed(MouseButton::Left)
                        {
                            process(&mut game, Action::TakeTreasure(t));
                        }
                    }
                }

                PlayerAction::Normal => {
                    if swap_mode {
                        // Swap mode: digits 1-4 toggle a whole colour in/out,
                        // Enter performs the swap, Esc abandons it.
                        let ps = game.players.get(game.next_player());
                        for (d, colour) in [
                            (1u8, TileType::Red),
                            (2, TileType::Blue),
                            (3, TileType::Green),
                            (4, TileType::Black),
                        ] {
                            if is_key_pressed(match d {
                                1 => KeyCode::Key1,
                                2 => KeyCode::Key2,
                                3 => KeyCode::Key3,
                                _ => KeyCode::Key4,
                            }) {
                                let have = ps.get_hand(colour);
                                let field = match colour {
                                    TileType::Red => &mut swap_counts.red,
                                    TileType::Blue => &mut swap_counts.blue,
                                    TileType::Green => &mut swap_counts.green,
                                    _ => &mut swap_counts.black,
                                };
                                *field = if *field == 0 { have } else { 0 };
                            }
                        }
                        if is_key_pressed(KeyCode::Enter) {
                            if swap_counts.sum() > 0
                                && game
                                    .validate_action(
                                        Action::ReplaceTile(swap_counts),
                                        game.next_state(),
                                    )
                                    .is_ok()
                            {
                                process(&mut game, Action::ReplaceTile(swap_counts));
                            }
                            swap_mode = false;
                            swap_counts = Tiles {
                                red: 0,
                                black: 0,
                                green: 0,
                                blue: 0,
                            };
                        }
                        if is_key_pressed(KeyCode::Escape) {
                            swap_mode = false;
                            swap_counts = Tiles {
                                red: 0,
                                black: 0,
                                green: 0,
                                blue: 0,
                            };
                        }
                    } else {
                        if is_key_pressed(KeyCode::X) {
                            swap_mode = true;
                            catastrophe_mode = false;
                            swap_counts = Tiles {
                                red: 0,
                                black: 0,
                                green: 0,
                                blue: 0,
                            };
                            ui.selected = None;
                        }
                        // C arms catastrophe placement; the board click below
                        // fires it. Esc cancels, matching swap mode.
                        if is_key_pressed(KeyCode::C) {
                            catastrophe_mode = !catastrophe_mode;
                            ui.selected = None;
                        }
                        if is_key_pressed(KeyCode::Escape) {
                            catastrophe_mode = false;
                        }
                        if is_key_pressed(KeyCode::P) {
                            process(&mut game, Action::Pass);
                        }
                    }
                }
            }
        }

        // if clicked on hand or grid
        if human_turn && is_mouse_button_pressed(MouseButton::Left) {
            if swap_mode {
                // Clicking a hand tile cycles how many of that colour to
                // discard: 0 → 1 → … → held → 0.
                for (hand, pos) in ui.get_hand(&game, true) {
                    if !in_tile(mouse_logical, pos) {
                        continue;
                    }
                    if let Ok(tile_type) = hand {
                        let have = game.players.get(game.next_player()).get_hand(tile_type);
                        let field = match tile_type {
                            TileType::Red => &mut swap_counts.red,
                            TileType::Blue => &mut swap_counts.blue,
                            TileType::Green => &mut swap_counts.green,
                            TileType::Black => &mut swap_counts.black,
                            TileType::Empty => continue,
                        };
                        *field = (*field + 1) % (have + 1);
                    }
                    break;
                }
            } else if catastrophe_mode && in_grid(mouse_logical) {
                // A catastrophe is placed from the mode, not from a held piece:
                // any square the engine accepts takes it, and the mode disarms
                // either way, exactly as clicking an illegal square drops a
                // held tile. The ghost below already showed whether this click
                // would take.
                let pos = logical_to_grid(mouse_logical);
                let action = Action::PlaceCatastrophe(pos);
                if game.validate_action(action, game.next_state()).is_ok() {
                    process(&mut game, action);
                }
                catastrophe_mode = false;
            } else {
                // if we are holding a tile
                if let Some(holding_type) = ui.selected {
                    if in_grid(mouse_logical) {
                        let pos = logical_to_grid(mouse_logical);

                        let action = match holding_type {
                            Ok(tile_type) => Action::PlaceTile { pos, tile_type },
                            Err(leader) => Action::PlaceLeader { pos: pos, leader },
                        };

                        if let Ok(()) = game.validate_action(action, game.next_state()) {
                            process(&mut game, action);
                        }
                    }

                    ui.selected = None;
                } else if matches!(game.next_action(), PlayerAction::Normal)
                    && in_grid(mouse_logical)
                {
                    // Nothing is held: clicking one of your own leaders on the
                    // board picks it up to move it (rulebook L45-49). The engine
                    // lifts the leader from its old square when the placement is
                    // made, so the same PlaceLeader action serves a placement and
                    // a move; only the UI was missing the pick-up.
                    let pos = logical_to_grid(mouse_logical);
                    let leader = game.board.get_leader(pos);
                    if leader != Leader::None && game.board.get_player(pos) == game.next_player() {
                        ui.selected = Some(Err(leader));
                    }
                }

                for (i, pos) in ui.get_hand(&game, true) {
                    if in_tile(mouse_logical, pos) {
                        ui.selected = Some(i);
                        catastrophe_mode = false;
                        break;
                    }
                }
            }
        }

        // if we are holding a tile
        if human_turn && !swap_mode {
            if let Some(holding_type) = ui.selected {
                // if clicked in the grid
                let pos = if in_grid(mouse_logical) {
                    // snap to grid
                    let x = (mouse_logical.x - LOGICAL_GRID_START_X) / CELL;
                    let grid_x = x.floor();
                    let x = grid_x * CELL + LOGICAL_GRID_START_X;
                    let y = (mouse_logical.y - LOGICAL_GRID_START_Y) / CELL;
                    let grid_y = y.floor();
                    let y = grid_y * CELL + LOGICAL_GRID_START_Y;

                    let action = match holding_type {
                        Ok(tile_type) => Action::PlaceTile {
                            pos: pos!(grid_y as u8, grid_x as u8),
                            tile_type,
                        },
                        Err(leader) => Action::PlaceLeader {
                            pos: pos!(grid_y as u8, grid_x as u8),
                            leader,
                        },
                    };
                    match game.validate_action(action, game.next_state()) {
                        Ok(_) => Some(vec2(x, y)),
                        Err(_) => None,
                    }
                } else {
                    Some(mouse_logical)
                };

                if let Some(pos) = pos {
                    match holding_type {
                        Ok(t) => ui.textures.draw_tile_logical(t, pos),
                        Err(l) => ui.textures.draw_leader_logical(l, game.next_player(), pos),
                    }
                }
            }
        }

        // Armed catastrophe: the same ghost treatment as a held tile, but the
        // piece is not in the hand. It only appears where the engine accepts
        // the placement (R11.1: empty or tiled, no leader, treasure or
        // monument), so hovering around answers "can it go here" without a
        // separate highlight pass over the hundred-odd legal squares.
        if human_turn && catastrophe_mode && in_grid(mouse_logical) {
            let pos = logical_to_grid(mouse_logical);
            if game
                .validate_action(Action::PlaceCatastrophe(pos), game.next_state())
                .is_ok()
            {
                ui.textures
                    .draw_texture_at_grid(ui.textures.catastrophe, pos);
            }
        }

        draw_conflict(&game, human_seat);
        ui.draw_monument_choice(&game);
        if human_turn {
            if let PlayerAction::AddSupport(colour) = game.next_action() {
                let have = game.players.get(game.next_player()).get_hand(colour);
                let msg = match pending_support {
                    Some(n) => format!(
                        "Commit {n} {} tile(s) — ENTER to confirm, another number to change",
                        colour_name(colour)
                    ),
                    None => format!(
                        "How many {} tiles? press 0-{have}, then ENTER",
                        colour_name(colour)
                    ),
                };
                draw_banner(&msg);
            }
        }
        let hint = if swap_mode {
            Some(format!(
                "SWAP  R{} B{} G{} K{}  — Enter to swap, Esc to cancel, click a tile to change",
                swap_counts.red, swap_counts.blue, swap_counts.green, swap_counts.black,
            ))
        } else if let Some(n) = pending_support {
            Some(format!(
                "WAR — committing {n}; press Enter to confirm or another digit to change"
            ))
        } else if catastrophe_mode {
            Some(catastrophe_hint(
                game.players.get(game.next_player()).num_catastrophes,
            ))
        } else {
            None
        };
        draw_status(
            &game,
            human_seat,
            ui.textures.marks,
            &ui.human_name,
            ui.opponents_visible(),
            pending.is_some(),
            hint.as_deref(),
        );

        // Present the frame only once every overlay is queued. Drawing these
        // after `next_frame` put them in the *next* frame's command list, where
        // the `clear_background` at the top of the loop erased them before they
        // were ever shown — so the conflict panel, monument choices and score
        // bar were invisible. Only `ui.draw` (the board and circles) appeared.
        next_frame().await;

        if is_key_pressed(KeyCode::S) {
            screenshot("screenshot.png");
        }

        // D writes the whole position — engine and UI mode — so a stuck game can
        // be reloaded and diagnosed offline with `inspect dump.json`.
        if is_key_pressed(KeyCode::D) {
            let selected = match ui.selected {
                Some(Ok(t)) => Some(format!("tile {t:?}")),
                Some(Err(l)) => Some(format!("leader {l:?}")),
                None => None,
            };
            let dump = GameDump {
                game: game.clone(),
                human_seat,
                self_play,
                swap_mode,
                catastrophe_mode,
                pending_support,
                selected,
                note: String::new(),
            };
            match dump.save("dump.json") {
                Ok(()) => println!(
                    "dumped state to dump.json (next {:?}: {:?})",
                    game.next_player(),
                    game.next_action()
                ),
                Err(e) => println!("could not dump state: {e}"),
            }
        }

        // The human takes `human_seat`; every other seat is played by the agent.
        let should_ai_play = self_play || game.next_player() != human_seat;

        if my_turn
            && human_turn
            && (is_key_pressed(KeyCode::Backspace) || is_key_pressed(KeyCode::U))
        {
            if let Some(prev) = undo.pop() {
                game = prev;
                ui.selected = None;
                swap_mode = false;
                catastrophe_mode = false;
                swap_counts = Tiles {
                    red: 0,
                    black: 0,
                    green: 0,
                    blue: 0,
                };
                pending_support = None;
                // The restored state is the start of this turn, which is already
                // on the stack's terms: don't immediately snapshot it again.
                turn_open = true;
                for a in agents.iter_mut() {
                    a.reset_tree();
                }
            }
        }

        if should_ai_play {
            // In self-play mode, stop after MAX_MOVES
            if self_play && move_count >= MAX_MOVES {
                println!("\n=== Stopped after {} moves ===", move_count);
                clear_background(LIGHTGRAY);
                ui.draw(&game);
                screenshot("after_10_moves.png");
                next_frame().await;
                next_frame().await;
                return;
            }

            let seat = game.next_player().index().unwrap_or(0);
            match pending {
                // Show the "thinking" frame *before* the search, not after: the
                // search is synchronous and blocks the render loop, and an
                // indicator that appears once the freeze is over is worse than
                // none. The 200 ms floor keeps it on screen when the search is
                // quick enough that a single frame would be missed.
                None => {
                    pending = Some(Instant::now());
                }
                Some(t) if t.elapsed().as_millis() < 200 => {}
                Some(_) => {
                    pending = None;
                    match agents[seat].search(&game).map(|r| r.action) {
                        Some(m) => {
                            process(&mut game, m);
                            move_count += 1;
                        }
                        None => {
                            if !game.state.is_empty() {
                                println!("no legal move found; stopping");
                                screenshot("no_move.png");
                                return;
                            }
                        }
                    }
                }
            }
        } else {
            pending = None;
        }
    }
}

fn net_is_some(agents: &[AzAgent]) -> bool {
    agents.first().map(|a| a.net.is_some()).unwrap_or(false)
}

/// `0`-`9` on the number row, or the numpad equivalent, for one frame.
fn digit_pressed() -> Option<u8> {
    const KEYS: [(KeyCode, u8); 20] = [
        (KeyCode::Key0, 0),
        (KeyCode::Key1, 1),
        (KeyCode::Key2, 2),
        (KeyCode::Key3, 3),
        (KeyCode::Key4, 4),
        (KeyCode::Key5, 5),
        (KeyCode::Key6, 6),
        (KeyCode::Key7, 7),
        (KeyCode::Key8, 8),
        (KeyCode::Key9, 9),
        (KeyCode::Kp0, 0),
        (KeyCode::Kp1, 1),
        (KeyCode::Kp2, 2),
        (KeyCode::Kp3, 3),
        (KeyCode::Kp4, 4),
        (KeyCode::Kp5, 5),
        (KeyCode::Kp6, 6),
        (KeyCode::Kp7, 7),
        (KeyCode::Kp8, 8),
        (KeyCode::Kp9, 9),
    ];
    KEYS.iter()
        .find(|(k, _)| is_key_pressed(*k))
        .map(|(_, d)| *d)
}

/// The seat's short name, marking the human.
fn seat_tag(p: Player, human: Player) -> String {
    let n = match p {
        Player::Player1 => "P1",
        Player::Player2 => "P2",
        Player::Player3 => "P3",
        Player::Player4 => "P4",
        Player::None => "??",
    };
    if p == human {
        format!("YOU ({n})")
    } else {
        n.to_string()
    }
}

/// A box above the status bar showing each live conflict.
///
/// Without this the game asks "commit 0-4 tiles" with no indication of who is
/// attacking, what the current numbers are, or what a tie does — and the answer
/// to "why did I lose that war" is invisible. The figures are recomputed from
/// the board (`TnEGame::conflict_standings`), not read off the conflict record,
/// so what is shown is what the resolution will use.
fn draw_conflict(game: &TnEGame, human: Player) {
    let lines = conflict_lines(game, human);
    if lines.is_empty() {
        return;
    }
    let sw = screen_width();
    let sh = screen_height();
    let h = 18.0 + 18.0 * lines.len() as f32;
    let top = sh - BAR_H - h;
    draw_rectangle(0.0, top, sw, h, Color::new(0.10, 0.07, 0.05, 0.95));
    draw_line(0.0, top, sw, top, 1.5, Color::new(0.85, 0.72, 0.35, 0.9));
    for (i, l) in lines.iter().enumerate() {
        draw_text(l, 12.0, top + 15.0 + i as f32 * 18.0, 15.0, WHITE);
    }
}

/// A centred banner for a decision that is waiting on a confirmation key.
///
/// The war's tile amount is chosen with the number keys and confirmed with
/// Enter; without a loud prompt the keys look like they do nothing.
fn draw_banner(msg: &str) {
    let sw = screen_width();
    let sh = screen_height();
    let w = measure_text(msg, None, 22, 1.0).width + 40.0;
    let x = (sw - w) / 2.0;
    let y = sh * 0.42;
    draw_rectangle(x, y, w, 44.0, Color::new(0.05, 0.04, 0.03, 0.92));
    draw_rectangle_lines(x, y, w, 44.0, 2.0, Color::new(0.85, 0.72, 0.35, 1.0));
    draw_text(msg, x + 20.0, y + 29.0, 22.0, YELLOW);
}

/// One line per live conflict, naming both sides and the running arithmetic.
///
/// Every conflict is listed, not just the first: a tile can join two kingdoms
/// that share leaders of several colours, and the player is asked to choose the
/// order. Showing one line while offering four choices is how a player ends up
/// believing the game asked about a colour that is not in conflict.
fn conflict_lines(game: &TnEGame, human: Player) -> Vec<String> {
    if game.next_action() == PlayerAction::Normal {
        return Vec::new();
    }
    game.conflict_standings()
        .iter()
        .map(|c| {
            let kind = if c.is_internal { "REVOLT" } else { "WAR" };
            let winner = c.leader();
            let outcome = if c.attacker_total() == c.defender_total() {
                "tie -> defender"
            } else {
                "winning"
            };
            format!(
                "{kind} over {}: attacker {} {}+{}={}   defender {} {}+{}={}   -> {} {}",
                colour_name(c.colour),
                seat_tag(c.attacker, human),
                c.attacker_base,
                c.attacker_support,
                c.attacker_total(),
                seat_tag(c.defender, human),
                c.defender_base,
                c.defender_support,
                c.defender_total(),
                seat_tag(winner, human),
                outcome,
            )
        })
        .collect()
}

/// Every leader square involved in a live conflict — both sides, every colour.
///
/// The circle overlay used to be built from `PlayerAction::SelectLeader`, which
/// only knows the active player's options, so a conflict between two other
/// seats drew nothing at all. These positions come from the conflict records
/// themselves, so both participants are always marked.
fn conflict_leader_positions(game: &TnEGame) -> Vec<Pos> {
    let mut positions = Vec::new();
    if let Some(c) = game.internal_conflict.as_ref() {
        positions.push(c.attacker_pos);
        positions.push(c.defender_pos);
    }
    if let Some(ec) = game.external_conflict.as_ref() {
        for c in ec.conflicts.iter() {
            positions.push(c.attacker_pos);
            positions.push(c.defender_pos);
        }
    }
    positions
}

/// Every leader square of a live external conflict, paired with its colour.
///
/// The colour is what `WarSelectLeader` wants; the square is where the click
/// lands. Both sides of every conflict are included, because the chooser is
/// the active player and not necessarily a combatant — a tile joining two
/// other seats' kingdoms makes them fight, and the ordering choice still
/// belongs to the tile's player.
fn war_selectable_leaders(game: &TnEGame) -> Vec<(Leader, Pos)> {
    let Some(ex) = game.external_conflict.as_ref() else {
        return Vec::new();
    };
    ex.conflicts
        .iter()
        .flat_map(|c| {
            [
                (c.conflict_leader, c.attacker_pos),
                (c.conflict_leader, c.defender_pos),
            ]
        })
        .collect()
}

/// The monument swatches a player is choosing between, as (label, type).
///
/// The keyboard numbers a choice but does not show what the choice *is* — six
/// two-colour monuments are not distinguishable from "K+B" alone, and there is
/// no artwork on the board for a monument that has not been built yet.
fn monument_options(game: &TnEGame) -> Vec<(String, MonumentType)> {
    match game.next_action() {
        PlayerAction::BuildMonument(_, avail) => avail
            .iter()
            .enumerate()
            .map(|(i, m)| (format!("{} {}", i + 1, monument_name(*m)), *m))
            .collect(),
        _ => Vec::new(),
    }
}

/// What the game is currently waiting for, in words.
///
/// The pending action is the only thing that says which input is wanted — a war
/// is waiting for a number of tiles, a formed 2x2 for a monument choice, a
/// treasure for a click — and without spelling it out the number keys look like
/// they do nothing. This is the difference between a playable game and one that
/// appears frozen.
fn prompt(game: &TnEGame) -> Option<String> {
    let me = game.next_player();
    let hand = game.players.get(me);
    Some(match game.next_action() {
        PlayerAction::Normal => return None,
        PlayerAction::SelectLeader { .. } => {
            "WAR — click a circled leader to resolve that colour".to_string()
        }
        PlayerAction::AddSupport(colour) => {
            let have = hand.get_hand(colour);
            format!(
                "WAR — commit {} ({}) tiles: press 0-{have}   (you hold {have})",
                colour_name(colour),
                colour_hint(colour),
            )
        }
        PlayerAction::TakeTreasure(_) => "click a highlighted treasure to take it".to_string(),
        PlayerAction::BuildMonument(_, avail) => {
            let opts: Vec<String> = avail
                .iter()
                .enumerate()
                .map(|(i, m)| format!("{}={}", i + 1, monument_name(*m)))
                .collect();
            format!(
                "2x2 formed — build [{}]  or press N to decline",
                opts.join("  ")
            )
        }
    })
}

/// The status text while catastrophe mode is armed.
///
/// The mode exists because the hand column has no free row for a catastrophe
/// (six tiles plus four leaders already fill it), so the C key is the only
/// place the action appears. The text names the consequence players ask about
/// most — a catastrophe can empty a leader's last temple and take the leader
/// with it (L88) — because "the AI put it on my leader" is exactly how that
/// eviction reads when both changes land between two frames.
fn catastrophe_hint(left: u8) -> String {
    if left == 0 {
        "CATASTROPHE — no tiles left to place; Esc cancels".to_string()
    } else {
        format!(
            "CATASTROPHE — click a space; leaders left without a temple are removed; \
             {left} left, Esc"
        )
    }
}

fn colour_name(c: TileType) -> &'static str {
    match c {
        TileType::Red => "red",
        TileType::Blue => "blue",
        TileType::Green => "green",
        TileType::Black => "black",
        TileType::Empty => "?",
    }
}

fn colour_hint(c: TileType) -> &'static str {
    match c {
        TileType::Red => "temple",
        TileType::Blue => "farm",
        TileType::Green => "market",
        TileType::Black => "settlement",
        TileType::Empty => "?",
    }
}

fn monument_name(m: MonumentType) -> &'static str {
    match m {
        MonumentType::RedGreen => "R+G",
        MonumentType::RedBlue => "R+B",
        MonumentType::GreenBlue => "G+B",
        MonumentType::BlackRed => "K+R",
        MonumentType::BlackGreen => "K+G",
        MonumentType::BlackBlue => "K+B",
    }
}

/// Bottom status bar: whose turn it is, every seat's live score, and whether an
/// opponent is thinking.
/// Height of the bottom bar. The panels above it (conflict, monument choice)
/// are laid out relative to this so they cannot overlap it.
const BAR_H: f32 = 58.0;
const MONUMENT_PANEL_H: f32 = 76.0;

/// One player's cubes, and the score they add up to.
///
/// The bar used to show only `calculate_score` — the weakest colour — which is
/// the number that decides the game but tells you nothing about *why* it is
/// that number, and in particular hides how many of each colour you still need.
/// This shows the four colour totals, the wild treasures, the final (weakest)
/// score, and names the colour(s) still holding the score down.
fn cube_line(ps: &crate::game::PlayerState) -> String {
    let need: String = ps
        .needed_colours()
        .iter()
        .map(|c| colour_letter(*c).to_string())
        .collect::<Vec<_>>()
        .join("/");
    format!(
        "R{} B{} G{} K{}{} = {}  need {}",
        ps.score_red,
        ps.score_blue,
        ps.score_green,
        ps.score_black,
        if ps.score_treasure > 0 {
            format!("  +{} wild", ps.score_treasure)
        } else {
            String::new()
        },
        ps.calculate_score(),
        need,
    )
}

fn colour_letter(c: TileType) -> char {
    match c {
        TileType::Red => 'R',
        TileType::Blue => 'B',
        TileType::Green => 'G',
        TileType::Black => 'K',
        TileType::Empty => '?',
    }
}

/// The always-visible key line in the bottom bar.
///
/// The catastrophe count rides here because it has no other surface: the hand
/// shows the six tiles and the off-board leaders, and the two catastrophes are
/// exactly what does not fit in that column. A human with no catastrophes left
/// still gets the entry (at 0) so the key does not vanish mid-game.
fn key_help(game: &TnEGame, human_seat: Player) -> String {
    match human_seat.index() {
        Some(i) => format!(
            "C catastrophe ({})   X swap   U undo   P pass   S screenshot   D dump",
            game.players.0[i].num_catastrophes
        ),
        None => "X swap   U undo   P pass   S screenshot   D dump".to_string(),
    }
}

fn human_label(name: &str) -> &str {
    if name.is_empty() {
        "you"
    } else {
        name
    }
}

/// Hit box of the "opponents" toggle in the status bar. The width is measured
/// from the longest label so it does not move when the state changes.
fn opponents_toggle_rect() -> (f32, f32, f32, f32) {
    let w = measure_text("opponents: hidden [H]", None, 13, 1.0).width + 10.0;
    (12.0, screen_height() - 19.0, w, 15.0)
}

fn toggle_opponents_clicked() -> bool {
    let (x, y, w, h) = opponents_toggle_rect();
    let (mx, my) = mouse_position();
    is_mouse_button_pressed(MouseButton::Left) && mx >= x && mx <= x + w && my >= y && my <= y + h
}

fn draw_status(
    game: &TnEGame,
    human_seat: Player,
    marks: SeatMarks,
    human_name: &str,
    show_opponents: bool,
    thinking: bool,
    extra: Option<&str>,
) {
    let sw = screen_width();
    let sh = screen_height();
    draw_rectangle(
        0.0,
        sh - BAR_H,
        sw,
        BAR_H,
        Color::new(0.08, 0.07, 0.06, 0.95),
    );
    draw_line(
        0.0,
        sh - BAR_H,
        sw,
        sh - BAR_H,
        1.5,
        Color::new(0.85, 0.72, 0.35, 0.9),
    );

    let to_move = game.next_player();
    let mut x = 12.0;
    for p in Player::seats(game.num_players) {
        let ps = game.players.get(p);
        let active = p == to_move;
        let mine = p == human_seat;
        let reveal = show_opponents || mine || human_seat == Player::None;
        let mark = marks.of(p).map(|m| m.name()).unwrap_or("");
        let head = if mine {
            format!(
                "{} {}{}",
                human_label(human_name),
                if active { "< " } else { "" },
                mark
            )
        } else if active {
            format!("< {mark}")
        } else {
            mark.to_string()
        };
        draw_text(
            &head,
            x,
            sh - 36.0,
            15.0,
            if active { YELLOW } else { LIGHTGRAY },
        );
        if reveal {
            draw_text(
                &cube_line(ps),
                x,
                sh - 18.0,
                15.0,
                if active {
                    WHITE
                } else {
                    Color::new(0.8, 0.8, 0.8, 1.0)
                },
            );
        }
        x += sw / game.num_players as f32 - 4.0;
    }

    let status = if thinking {
        "opponent thinking...".to_string()
    } else if game.state.is_empty() {
        "game over".to_string()
    } else if let Some(e) = extra {
        e.to_string()
    } else if game.next_player() == human_seat {
        match prompt(game) {
            Some(p) => p,
            None => "your turn — click a piece on the right, then a square".to_string(),
        }
    } else {
        "your opponent is playing".to_string()
    };
    let colour = if thinking || game.next_player() != human_seat {
        LIGHTGRAY
    } else {
        YELLOW
    };

    // Status bar bottom line: the opponents toggle (a real click target, also
    // bound to H), then the ordinary key help.
    let (bx, by, bw, bh) = opponents_toggle_rect();
    let help_x = if human_seat == Player::None {
        12.0
    } else {
        let label = if show_opponents {
            "opponents: shown [H]"
        } else {
            "opponents: hidden [H]"
        };
        draw_rectangle(bx, by, bw, bh, Color::new(0.14, 0.12, 0.10, 1.0));
        draw_rectangle_lines(bx, by, bw, bh, 1.0, Color::new(0.85, 0.72, 0.35, 0.9));
        draw_text(
            label,
            bx + 5.0,
            by + 12.0,
            13.0,
            if show_opponents { YELLOW } else { LIGHTGRAY },
        );
        bx + bw + 14.0
    };
    draw_text(
        &key_help(game, human_seat),
        help_x,
        sh - 7.0,
        13.0,
        LIGHTGRAY,
    );
    let w = measure_text(&status, None, 15, 1.0).width;
    draw_text(&status, (sw - w - 12.0).max(320.0), sh - 6.0, 15.0, colour);
}

/// How a seat is named in the end screen.
fn seat_label(p: Player, ui: &GameUIState) -> String {
    let mark = ui.textures.marks.of(p).map(|m| m.name()).unwrap_or("?");
    if p == ui.human_seat {
        format!("{} ({mark})", human_label(&ui.human_name))
    } else {
        format!("AI {mark}")
    }
}

/// Final-results overlay. Unlike the live bar this always shows everyone's
/// cubes: the game is over, so there is nothing left to keep hidden.
fn draw_end_screen(game: &TnEGame, ui: &GameUIState) {
    let sw = screen_width();
    let sh = screen_height();
    draw_rectangle(0., 0., sw, sh, Color::new(0.03, 0.02, 0.02, 0.82));

    let standings = game.standings();
    let panel_w = (sw - 80.0).min(720.0);
    let panel_h = 150.0 + 44.0 * standings.len() as f32;
    let x = (sw - panel_w) / 2.;
    let y = (sh - panel_h) / 2.;
    draw_rectangle(x, y, panel_w, panel_h, Color::new(0.08, 0.07, 0.06, 0.97));
    draw_rectangle_lines(
        x,
        y,
        panel_w,
        panel_h,
        2.0,
        Color::new(0.85, 0.72, 0.35, 1.0),
    );

    let title = "GAME OVER";
    let tw = measure_text(title, None, 32, 1.0).width;
    draw_text(title, (sw - tw) / 2., y + 48., 32.0, YELLOW);

    let winner = game.winner();
    let winner_text = if winner == Player::None {
        "tie".to_string()
    } else {
        format!("winner: {}", seat_label(winner, ui))
    };
    let ww = measure_text(&winner_text, None, 20, 1.0).width;
    draw_text(&winner_text, (sw - ww) / 2., y + 82., 20.0, WHITE);

    for (i, (p, score)) in standings.iter().enumerate() {
        let top = y + 112.0 + i as f32 * 44.0;
        let label = seat_label(*p, ui);
        let line = format!("{}.  {label}   —   score {score}", i + 1);
        draw_text(
            &line,
            x + 34.0,
            top,
            19.0,
            if *p == ui.human_seat { YELLOW } else { WHITE },
        );
        draw_text(
            &cube_line(game.players.get(*p)),
            x + 34.0,
            top + 18.0,
            13.0,
            Color::new(0.78, 0.78, 0.78, 1.0),
        );
    }

    let hint = "press Q to quit  ·  S for a screenshot";
    let hw = measure_text(hint, None, 15, 1.0).width;
    draw_text(hint, (sw - hw) / 2., y + panel_h - 16.0, 15.0, LIGHTGRAY);
}

/// Remaining tiles in the bag, pinned to the top-right corner above the hand.
///
/// The end of the game is "the bag runs dry" (R13.1), and the hand column gives
/// no sign of how close that is. The count is the whole shared bag, not this
/// seat's hand.
fn draw_bag_count(game: &TnEGame) {
    let text = format!("bag {}", game.bag().sum());
    let size = 14.0;
    let margin = 6.0;
    let w = measure_text(&text, None, size as u16, 1.0).width;
    let x = screen_width() - w - margin;
    draw_rectangle(
        x - 4.0,
        margin - 2.0,
        w + 8.0,
        size + 4.0,
        Color::new(0.05, 0.04, 0.03, 0.75),
    );
    draw_text(&text, x, margin + size, size, YELLOW);
}

fn screenshot(filename: &str) {
    get_screen_data().export_png(filename);
}

fn mouse_position_logical() -> Vec2 {
    let (x, y) = mouse_position();
    let mouse_logical = physical_to_logical(vec2(x, y));
    mouse_logical
}

fn in_grid(Vec2 { x, y }: Vec2) -> bool {
    x > LOGICAL_GRID_START_X
        && x < LOGICAL_GRID_START_X + TILE_W * W as f32 + W as f32
        && y > LOGICAL_GRID_START_Y
        && y < LOGICAL_GRID_START_Y + TILE_W * H as f32 + H as f32
}

pub fn history_viewer(games: Vec<TnEGame>) {
    macroquad::Window::from_config(
        Conf {
            window_title: "Tigris and Euphrates".to_string(),
            window_width: 240 * 5,
            window_height: 160 * 5 + BAR_H as i32,
            high_dpi: false,
            window_resizable: false,
            ..Default::default()
        },
        run_history(games),
    );
}

pub fn play_self_play(game: TnEGame) {
    play_with_options(
        game,
        true,
        Player::None,
        default_cfg(400, 0.0),
        None,
        0,
        String::new(),
    )
}

/// Play config for a human-facing game.
///
/// No exploration noise and no move sampling: this is a game, not a training
/// run, and the agent should play its best move every time.
///
/// `alpha` is the blend onto the network; `main` defaults it to 0.7 when a
/// checkpoint is present.
pub fn default_cfg(sims: u32, alpha: f32) -> AzConfig {
    AzConfig {
        sims,
        dirichlet_alpha: 0.0,
        dirichlet_eps: 0.0,
        temperature: 0.0,
        max_depth: 12,
        max_children: 100,
        descend_to_horizon: true,
        // Average over eight hidden-hand deals instead of committing the whole
        // budget to one sampled deal. `sims` is split across them.
        determinizations: 8,
        alpha_policy: alpha,
        alpha_value: alpha,
        value_source: crate::az::ValueSource::Utility,
        ..AzConfig::default()
    }
}

/// Human plays `human_seat`; the agent plays every other seat.
pub fn play_against(
    game: TnEGame,
    human_seat: Player,
    cfg: AzConfig,
    net: Option<Net>,
    seed: u64,
    map_name: String,
) {
    play_with_options(game, false, human_seat, cfg, net, seed, map_name)
}

fn play_with_options(
    game: TnEGame,
    self_play: bool,
    human_seat: Player,
    cfg: AzConfig,
    net: Option<Net>,
    seed: u64,
    map_name: String,
) {
    let small = Image::from_file_with_format(include_bytes!("../assets/icon_small.png"), None)
        .bytes
        .leak()
        .try_into()
        .unwrap();
    let medium = Image::from_file_with_format(include_bytes!("../assets/icon_medium.png"), None)
        .bytes
        .leak()
        .try_into()
        .unwrap();
    let big = Image::from_file_with_format(include_bytes!("../assets/icon_big.png"), None)
        .bytes
        .leak()
        .try_into()
        .unwrap();
    let icon = Icon { small, medium, big };

    macroquad::Window::from_config(
        Conf {
            window_title: "Tigris and Euphrates".to_string(),
            window_width: 240 * 5,
            window_height: 160 * 5 + BAR_H as i32,
            high_dpi: false,
            window_resizable: false,
            icon: Some(icon),
            ..Default::default()
        },
        run(game, self_play, human_seat, cfg, net, seed, map_name),
    );
}

fn process(game: &mut TnEGame, action: Action) {
    let ret = game.process(action);
    if let Ok(_) = ret {
        println!("{:?}: {:?}", game.last_action_player, &action);
    } else {
        dbg!(ret.unwrap_err());
    }
}

#[cfg(test)]
mod prompt_tests {
    use super::*;
    use crate::maps::MapSpec;

    /// The shipped background art bakes the rulebook river into its pixels.
    /// A board with a different river must be painted from that river instead,
    /// otherwise the old river shows under the new temples.
    #[test]
    fn board_background_is_painted_from_its_own_river() {
        let base = Image::gen_image_color(BG_W as u16, BG_H as u16, rgb(BG_COLOR));
        let mut river = Bitboard::new();
        river.set(pos!(0, 0));

        assert!(board_image(&base, &RIVER, W as u8, H as u8).is_none());

        let img = board_image(&base, &river, 4, 3).expect("non-rulebook layout");
        let at = |x: usize, y: usize| img.get_pixel(x as u32, y as u32);
        // The top-left cell is water, painted over its top and left rules.
        assert_eq!(at(GRID_X + 1, GRID_Y + 1), rgb(WATER_COLOR));
        // The cell to its right is land, with the water's dark bank between.
        assert_eq!(at(GRID_X + GRID_CELL, GRID_Y + 1), rgb(WATER_EDGE));
        assert_eq!(at(GRID_X + GRID_CELL + 2, GRID_Y + 1), rgb(LAND_COLOR));
        // Past the 4x3 board the canvas is blank.
        assert_eq!(at(GRID_X + 4 * GRID_CELL + 2, GRID_Y + 2), rgb(BG_COLOR));
    }

    /// The prompt is the only thing that tells the player which input is wanted.
    /// A war asks for a *number of tiles* and a formed 2x2 asks for a monument
    /// choice, both on the same keys; if the text does not appear the game looks
    /// broken. These assert the strings name the colour, the count and the
    /// options, driven through real positions rather than hand-made state.
    #[test]
    fn prompts_describe_every_decision_phase() {
        let mut seen_support = false;
        let mut seen_monument = false;

        for seed in [20261u64, 7] {
            let mut game = MapSpec::default_map().start_game(4, seed);
            let mut agent = crate::puct::Puct::new(
                crate::puct::PuctConfig {
                    sims: 40,
                    ..Default::default()
                },
                seed,
            );
            for _ in 0..3000 {
                if game.state.is_empty() {
                    break;
                }
                // Normal play needs no prompt: the board itself says what to do.
                let p = match game.next_action() {
                    PlayerAction::Normal => {
                        assert!(prompt(&game).is_none(), "Normal must not prompt");
                        let Some(pick) = minimax::Strategy::choose_move(&mut agent, &game) else {
                            break;
                        };
                        if game.process(pick).is_err() {
                            break;
                        }
                        continue;
                    }
                    _ => prompt(&game)
                        .unwrap_or_else(|| panic!("{:?} produced no prompt", game.next_action())),
                };
                match game.next_action() {
                    PlayerAction::AddSupport(colour) => {
                        seen_support = true;
                        let have = game.players.get(game.next_player()).get_hand(colour);
                        assert!(p.contains("WAR"), "support prompt lacks WAR: {p:?}");
                        assert!(
                            p.contains(colour_name(colour)),
                            "support prompt lacks the colour: {p:?}"
                        );
                        assert!(
                            p.contains(&format!("{have}")),
                            "support prompt lacks the count: {p:?}"
                        );
                    }
                    PlayerAction::BuildMonument(_, avail) => {
                        seen_monument = true;
                        assert!(
                            p.contains("N"),
                            "monument prompt lacks the decline key: {p:?}"
                        );
                        for m in avail.iter() {
                            assert!(
                                p.contains(monument_name(*m)),
                                "monument prompt omits {m:?}: {p:?}"
                            );
                        }
                    }
                    _ => {}
                }
                let Some(pick) = minimax::Strategy::choose_move(&mut agent, &game) else {
                    break;
                };
                if game.process(pick).is_err() {
                    break;
                }
            }
        }
        assert!(seen_support && seen_monument, "phases not reached");
    }
}

#[cfg(test)]
mod display_tests {
    use super::*;
    use crate::maps::MapSpec;

    /// The conflict panel and the circle overlay must agree with the game: one
    /// line per live conflict, both leaders of every conflict circled.
    ///
    /// The panel used to `.take(2)` (so a multi-colour war hid conflicts) and
    /// the overlay only circled the *active* player's leaders, so a war between
    /// two other seats drew nothing. Both were display bugs that made a colour
    /// look like it was not in conflict when it was.
    #[test]
    fn every_conflict_is_listed_and_circled() {
        let mut checked = 0;
        for seed in [20261u64, 7, 99, 1234] {
            let mut game = MapSpec::default_map().start_game(4, seed);
            let mut agent = crate::puct::Puct::new(
                crate::puct::PuctConfig {
                    sims: 40,
                    ..Default::default()
                },
                seed,
            );
            for _ in 0..4000 {
                if game.state.is_empty() {
                    break;
                }
                let standings = game.conflict_standings();
                let lines = conflict_lines(&game, Player::Player1);
                assert_eq!(
                    lines.len(),
                    standings.len(),
                    "the panel dropped a live conflict (seed {seed})"
                );
                let positions = conflict_leader_positions(&game);
                assert_eq!(
                    positions.len(),
                    standings.len() * 2,
                    "a conflict side was left uncircled (seed {seed})"
                );
                for c in &standings {
                    assert!(
                        lines.iter().any(|l| l.contains(colour_name(c.colour))),
                        "no panel line names the {:?} conflict (seed {seed})",
                        c.colour
                    );
                }
                if !standings.is_empty() {
                    checked += 1;
                }

                if let PlayerAction::BuildMonument(_, avail) = game.next_action() {
                    let opts = monument_options(&game);
                    assert_eq!(opts.len(), avail.len(), "monument options dropped a choice");
                    for (i, (label, m)) in opts.iter().enumerate() {
                        assert_eq!(*m, avail[i]);
                        assert!(
                            label.starts_with(&(i + 1).to_string()),
                            "monument option {i} does not show its number: {label:?}"
                        );
                    }
                }

                let Some(pick) = minimax::Strategy::choose_move(&mut agent, &game) else {
                    break;
                };
                if game.process(pick).is_err() {
                    break;
                }
            }
        }
        assert!(checked > 0, "never reached a conflict");
    }

    /// The score line must show every colour, the wild treasures, and the
    /// colour(s) still holding the score down.
    #[test]
    fn score_line_names_the_bottleneck_colour() {
        let mut ps = crate::game::PlayerState::new();
        ps.score_red = 3;
        ps.score_blue = 1;
        ps.score_green = 4;
        ps.score_black = 2;
        let line = cube_line(&ps);
        assert!(
            line.contains("R3")
                && line.contains("B1")
                && line.contains("G4")
                && line.contains("K2")
        );
        assert!(line.contains("= 1"), "final score missing: {line:?}");
        assert!(
            line.contains("need B"),
            "bottleneck colour not named: {line:?}"
        );

        // A treasure lifts the weakest colour, so blue and black are now tied low.
        ps.score_treasure = 1;
        let line = cube_line(&ps);
        assert!(line.contains("+1 wild"));
        assert!(line.contains("need B/K"), "{line:?}");
    }

    /// The chosen icon goes to the human's seat and every active seat still
    /// gets a distinct mark, for every player count and every starting seat.
    #[test]
    fn chosen_icon_is_kept_and_unique() {
        for n in 2..=4u8 {
            for human in Player::seats(n) {
                for chosen in SeatMark::ALL {
                    let marks = SeatMarks::for_human(human, chosen, n);
                    assert_eq!(marks.of(human), Some(chosen));
                    let used: Vec<SeatMark> = Player::seats(n)
                        .iter()
                        .map(|p| marks.of(*p).unwrap())
                        .collect();
                    for (i, a) in used.iter().enumerate() {
                        for b in &used[i + 1..] {
                            assert_ne!(a, b, "{n}p {human:?} chose {chosen:?}");
                        }
                    }
                }
            }
        }
    }

    /// Catastrophe placement must be reachable from the UI.
    ///
    /// The engine has always accepted `PlaceCatastrophe`, but nothing in the
    /// window offered it: the hand column shows six tiles and the off-board
    /// leaders and has no row to spare, so the key line and the armed hint are
    /// the action's whole surface. They were missing, which is why a human
    /// could pass, swap, place and move but never drop a catastrophe.
    #[test]
    fn catastrophe_placement_is_reachable_from_the_ui() {
        let game = MapSpec::default_map().start_game(4, 7);

        let help = key_help(&game, Player::Player1);
        assert!(help.contains("C catastrophe"), "{help:?}");
        assert!(help.contains("(2)"), "remaining count missing: {help:?}");
        // A seatless run (self-play) has no hand to spend catastrophes from.
        let watching = key_help(&game, Player::None);
        assert!(!watching.contains("catastrophe"), "{watching:?}");

        assert!(catastrophe_hint(1).contains("1 left"));
        assert!(catastrophe_hint(0).contains("no tiles left"));

        // The gate the click uses — validate_action, then process — must find
        // at least one square on a fresh board, or C would arm and never fire.
        let mut spot = None;
        for x in 0..H {
            for y in 0..W {
                let p = pos!(x as u8, y as u8);
                if game
                    .validate_action(Action::PlaceCatastrophe(p), game.next_state())
                    .is_ok()
                {
                    spot = Some(p);
                    break;
                }
            }
            if spot.is_some() {
                break;
            }
        }
        let spot = spot.expect("no legal catastrophe square on the default map");
        let mut game = game;
        let placer = game.next_player();
        game.process(Action::PlaceCatastrophe(spot)).unwrap();
        assert!(game.board.get_catastrophe(spot));
        assert_eq!(game.players.get(placer).num_catastrophes, 1);
    }

    /// The order of a war's colours is chosen by the active player (L66-67),
    /// who may own no leader in it: a tile joining two other seats' kingdoms
    /// makes *them* fight. The UI used to look each offered colour up among
    /// the chooser's own leaders, so that war offered no clickable square at
    /// all and the game stopped.
    ///
    /// Board copied from the engine's
    /// `active_player_chooses_the_order_of_conflicting_colours`: P2's kingdom
    /// on the left, P3's on the right, joined only by (3,8); P1 places the
    /// joining tile and has no leader in the war.
    #[test]
    fn war_order_is_clickable_when_the_chooser_has_no_leader_in_it() {
        let mut game = TnEGame::with_start(3, 4242, Player::Player1);
        game.board.set_tile_type(pos!(3, 5), TileType::Red);
        game.board.set_leader(pos!(3, 6), Leader::Red);
        game.board.set_player(pos!(3, 6), Player::Player2);
        game.board.set_leader(pos!(3, 7), Leader::Black);
        game.board.set_player(pos!(3, 7), Player::Player2);
        game.players.0[1].placed_red_leader = Some(pos!(3, 6));
        game.players.0[1].placed_black_leader = Some(pos!(3, 7));

        game.board.set_leader(pos!(3, 9), Leader::Black);
        game.board.set_player(pos!(3, 9), Player::Player3);
        game.board.set_leader(pos!(3, 10), Leader::Red);
        game.board.set_player(pos!(3, 10), Player::Player3);
        game.board.set_tile_type(pos!(3, 11), TileType::Red);
        game.players.0[2].placed_black_leader = Some(pos!(3, 9));
        game.players.0[2].placed_red_leader = Some(pos!(3, 10));

        game.players.0[0].hand_red = 1;
        game.process(Action::PlaceTile {
            pos: pos!(3, 8),
            tile_type: TileType::Red,
        })
        .unwrap();

        assert_eq!(game.next_player(), Player::Player1);
        assert!(matches!(
            game.next_action(),
            PlayerAction::SelectLeader { .. }
        ));

        let clickable = war_selectable_leaders(&game);
        let colours: Vec<Leader> = clickable.iter().map(|(l, _)| *l).collect();
        assert!(
            colours.contains(&Leader::Red) && colours.contains(&Leader::Black),
            "both conflicts must be clickable: {clickable:?}"
        );
        for (leader, pos) in clickable.iter().copied() {
            assert_ne!(
                game.board.get_player(pos),
                Player::Player1,
                "the chooser owns no side of this war"
            );
            assert!(
                game.validate_action(Action::WarSelectLeader(leader), game.next_state())
                    .is_ok(),
                "clicking {pos:?} for {leader:?} must be accepted"
            );
        }

        // Resolving red leaves the black conflict, still to P1's choice.
        game.process(Action::WarSelectLeader(Leader::Red)).unwrap();
        game.process(Action::AddSupport(0)).unwrap();
        game.process(Action::AddSupport(0)).unwrap();
        assert_eq!(game.next_player(), Player::Player1);
        let remaining = war_selectable_leaders(&game);
        assert_eq!(
            remaining.len(),
            2,
            "the black conflict's two sides must remain clickable: {remaining:?}"
        );
    }
}
