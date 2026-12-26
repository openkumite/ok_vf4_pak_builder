//! The setup, table and result of `party.rs`'s modes. The disc has no words for them: they are plain letters over the
//! character select's own pictures.
use super::{cell_at, Front};
use crate::art;
use crate::hud::SEAT_COLOURS;
use crate::party::{Mode, Row, Setup, Table, LEVELS, NAME};
use crate::rules::menu::ROSTER;
use kumite_sdk::ui::{pos2, Align2, Color32, FontId, Painter, Pos2, Rect};

const GOLD: Color32 = Color32::from_rgb(255, 214, 90);

/// The 512 x 448 screen's place in the picture, and its letters.
struct Page<'a>(&'a Painter, Rect);

impl<'a> Page<'a> {
    fn new(p: &'a Painter) -> Self {
        Self(p, art::fit(p.screen))
    }

    fn at(&self, x: f32, y: f32) -> Pos2 {
        pos2(self.1.left() + x * self.1.width() / 512.0, self.1.top() + y * self.1.height() / 448.0)
    }

    fn fill(&self, [x0, y0, x1, y1]: [f32; 4], colour: Color32) {
        self.0.rect_filled(Rect::from_min_max(self.at(x0, y0), self.at(x1, y1)), 0.0, colour);
    }

    fn text(&self, x: f32, y: f32, align: Align2, s: &str, size: f32, colour: Color32) {
        self.0.text(self.at(x, y), align, s, FontId::proportional(size * self.1.height() / 448.0), colour);
    }
}

impl Front {
    pub fn draw_party_setup(&mut self, p: &Painter, setup: &Setup, waiting: Option<&str>, frame: u32) {
        let page = Page::new(p);
        p.rect_filled(p.screen, 0.0, Color32::BLACK);
        self.image(p, "ui/wallpaper/wp_001.png", [0.0, 0.0, 512.0, 448.0], [0.0, 0.0, 512.0, 448.0], 255);
        page.fill([40.0, 48.0, 472.0, 380.0], Color32::from_rgba_unmultiplied(0, 20, 40, 215));
        self.window(p, [32.0, 40.0, 480.0, 400.0]);
        page.text(256.0, 72.0, Align2::CENTER_CENTER, "4 PLAYERS / ONLINE", 22.0, GOLD);
        if let Some(waiting) = waiting {
            page.text(256.0, 180.0, Align2::CENTER_CENTER, &format!("ROOM {}", setup.room), 28.0, Color32::WHITE);
            page.text(256.0, 224.0, Align2::CENTER_CENTER, waiting, 16.0, Color32::WHITE);
            page.text(256.0, 360.0, Align2::CENTER_CENTER, if self.touch { "BACK: LEAVE" } else { "ESC / SELECT: LEAVE" }, 12.0, Color32::WHITE);
            return;
        }
        for (i, &row) in setup.rows().iter().enumerate() {
            let y = 116.0 + i as f32 * 32.0;
            let on = i == setup.row;
            let (name, value) = match row {
                Row::Play => ("PLAY", ["AT THIS COMPUTER", "HOST A ROOM", "JOIN A ROOM"][setup.play as usize].to_owned()),
                Row::Mode => ("MODE", setup.mode.name().to_owned()),
                Row::Level => ("COMPUTER'S LEVEL", LEVELS[setup.level].to_owned()),
                Row::Room => ("ROOM CODE", setup.room.clone()),
                Row::Name => ("YOUR NAME", setup.name.clone()),
                Row::Server => ("SERVER", setup.server.clone()),
                Row::Start => ("", "START".to_owned()),
            };
            if on {
                page.fill([52.0, y - 14.0, 460.0, y + 14.0], Color32::from_white_alpha(60));
            }
            page.text(64.0, y, Align2::LEFT_CENTER, name, 14.0, if on { GOLD } else { Color32::from_gray(200) });
            let edit = setup.edit.filter(|_| on);
            // (the end of a long address; while it is edited the part around the place)
            let end = edit.map_or(value.len(), |e| (e + 1).clamp(30.min(value.len()), value.len()));
            let from = end.saturating_sub(30);
            let mut shown = value.get(from..end).unwrap_or(&value).to_owned();
            if let Some(edit) = edit.filter(|_| frame & 16 != 0) {
                shown.insert((edit - from).min(shown.len()), '|');
            }
            page.text(212.0, y, Align2::LEFT_CENTER, &shown, if row == Row::Server { 12.0 } else { 16.0 }, Color32::WHITE);
        }
        let hint = match (setup.note.is_empty(), setup.edit, setup.now()) {
            (false, ..) => setup.note.as_str(),
            (_, Some(_), _) if self.touch => "UP / DOWN: LETTER   G: DELETE   START: DONE",
            (_, Some(_), _) => "TYPE IT, ENTER: DONE   (PAD: UP / DOWN LETTER, G DELETES)",
            (.., Row::Room) if setup.play == crate::party::Play::Host => "The others join with this code.",
            (.., Row::Mode) if setup.mode != Mode::Duel => "The computer plays the seats nobody takes.",
            (.., Row::Server) => "All of a room need the same matchbox server.",
            _ => "LEFT / RIGHT: CHANGE   P: OK   G: BACK",
        };
        page.text(256.0, 360.0, Align2::CENTER_CENTER, hint, 12.0, if setup.note.is_empty() { Color32::WHITE } else { GOLD });
    }

    /// `me`: online, this computer's token and the room's code.
    pub fn draw_table(&mut self, p: &Painter, t: &Table, me: Option<(u64, &str)>, frame: u32) {
        let page = Page::new(p);
        self.selector_sky(p);
        let set = "dsp_selector";
        let n = t.seats.len();
        let width = 504.0 / n as f32;
        for (i, seat) in t.seats.iter().enumerate() {
            let (x, colour) = (4.0 + i as f32 * width, SEAT_COLOURS[if n == 2 { i * 2 } else { i }]);
            page.fill([x + 2.0, 40.0, x + width - 2.0, 284.0], Color32::from_rgba_unmultiplied(0, 24, 48, 170));
            page.fill([x + 2.0, 40.0, x + width - 2.0, 44.0], colour);
            let costume = t.seats[..i].iter().filter(|s| s.slot == seat.slot).count() % 2;
            self.table_figure(p, seat.slot, costume, [x + 2.0, 60.0, x + width - 2.0, 252.0]);
            page.fill([x + 2.0, 252.0, x + width - 2.0, 284.0], Color32::from_black_alpha(170));
            let name = t.name(i);
            page.text(x + width / 2.0, 52.0, Align2::CENTER_CENTER, &name, 15.0, colour);
            page.text(x + width / 2.0, 260.0, Align2::CENTER_CENTER, super::NAMES[seat.slot], 13.0, Color32::WHITE);
            let status = match (seat.owner, seat.ready) {
                (None, _) => LEVELS[t.level],
                (_, true) => "READY",
                (Some(o), _) if me.is_some_and(|m| m.0 == o) => "YOU",
                _ => "CHOOSING",
            };
            page.text(x + width / 2.0, 275.0, Align2::CENTER_CENTER, status, 11.0, if seat.ready { GOLD } else { Color32::from_gray(200) });
        }
        if t.mode == Mode::Teams {
            page.text(256.0, 160.0, Align2::CENTER_CENTER, "VS", 30.0, GOLD);
        }
        for slot in 0..ROSTER.len() {
            let chosen = t.seats.iter().any(|s| s.owner.is_some() && s.slot == slot);
            self.set_frame(p, set, Some(10), slot + 32, [0.0; 2]);
            self.set_frame(p, set, Some(10), slot + usize::from(chosen) * 16, [0.0; 2]);
            self.set_frame_style(p, set, (Some(11), slot), [0.0; 2], [1.0; 2], Color32::from_white_alpha(if chosen { 255 } else { 128 }));
        }
        for (i, seat) in t.seats.iter().enumerate().filter(|(_, s)| s.owner.is_some()) {
            let ([x, y], colour) = (cell_at(seat.slot), SEAT_COLOURS[if n == 2 { i * 2 } else { i }]);
            // (several on one cell: a ring in the other)
            let inner = t.seats[..i].iter().filter(|s| s.owner.is_some() && s.slot == seat.slot).count() as f32;
            let glow = if seat.ready { 255 } else { 130 + (frame % 60).abs_diff(30) as u8 * 4 };
            self.set_frame_turned(p, set, (5, 4), [x, y], 1.0 - 0.16 * inner, 0.0, Color32::from_rgba_unmultiplied(colour.r(), colour.g(), colour.b(), glow));
            page.text(x - 20.0 + 13.0 * inner, y - 24.0, Align2::CENTER_CENTER, &(i + 1).to_string(), 13.0, colour);
        }
        page.fill([0.0, 8.0, 512.0, 34.0], Color32::from_black_alpha(150));
        let heading = me.map_or_else(|| t.mode.name().to_owned(), |(_, room)| format!("{}     ROOM {room}", t.mode.name()));
        page.text(256.0, 21.0, Align2::CENTER_CENTER, &heading, 18.0, GOLD);
        page.fill([0.0, 418.0, 512.0, 448.0], Color32::from_black_alpha(150));
        let players = t.owners().len();
        let hint = match me {
            _ if t.decided(if me.is_some() { 2 } else { 1 }) => "HERE WE GO!",
            Some(_) if players < 2 => "WAITING FOR OTHERS: GIVE THEM THE ROOM'S CODE",
            None if players < n => "P: READY    K: NEXT SEAT    G: CHANGE    OTHER PLAYERS: PRESS A BUTTON TO JOIN",
            _ => "P: READY    K: NEXT SEAT    G: CHANGE    BACK: LEAVE",
        };
        page.text(256.0, 433.0, Align2::CENTER_CENTER, hint, 11.0, Color32::WHITE);
    }

    /// The character select's figure of a cell's character, cut to `to`.
    fn table_figure(&mut self, p: &Painter, slot: usize, costume: usize, to: [f32; 4]) {
        let entry = &self.selector["characters"][super::IDS[slot]];
        let appearance = costume ^ entry["appearance_xor"].as_u64().unwrap_or(0) as usize;
        let shift = [0, 1].map(|i| entry["costumes"][costume]["figure"][i].as_f64().unwrap_or(0.0) as f32);
        let art = format!("sel_cha/sel_cha_{}_{}p", super::ART[slot], appearance + 1);
        let page = Page::new(p);
        let cut = Rect::from_min_max(page.at(to[0], to[1]), page.at(to[2], to[3]));
        let scale = 0.62;
        let at = [(to[0] + to[2]) / 2.0 - 256.0 + shift[0] * scale, (to[1] + to[3]) / 2.0 - 224.0 + shift[1] * scale];
        p.clipped(cut, || self.set_frame_style(p, &art, (None, 1), at, [scale; 2], Color32::WHITE));
    }

    /// The connection, and over a fight of two who plays it.
    pub fn draw_online(&self, p: &Painter, status: &str, names: Option<[String; 2]>) {
        let page = Page::new(p);
        page.text(500.0, 440.0, Align2::RIGHT_BOTTOM, status, 10.0, if status.starts_with("PING") { Color32::from_gray(190) } else { GOLD });
        for (i, name) in names.into_iter().flatten().enumerate() {
            let (x, align) = [(16.0, Align2::LEFT_BOTTOM), (496.0, Align2::RIGHT_BOTTOM)][i];
            page.text(x, 30.0, align, &name.chars().take(NAME).collect::<String>(), 14.0, SEAT_COLOURS[i * 2]);
        }
    }

    /// `row`: the chosen one; None: the host chooses.
    pub fn draw_party_result(&mut self, p: &Painter, result: &str, row: Option<usize>) {
        let page = Page::new(p);
        page.fill([72.0, 140.0, 440.0, 292.0], Color32::from_rgba_unmultiplied(0, 20, 40, 225));
        self.window(p, [62.0, 130.0, 450.0, 312.0]);
        page.text(256.0, 166.0, Align2::CENTER_CENTER, result, 22.0, GOLD);
        let Some(row) = row else {
            page.text(256.0, 226.0, Align2::CENTER_CENTER, "WAITING FOR THE HOST", 15.0, Color32::WHITE);
            page.text(256.0, 262.0, Align2::CENTER_CENTER, "BACK: LEAVE", 12.0, Color32::WHITE);
            return;
        };
        for (i, name) in ["REMATCH", "CHARACTER SELECT", "MAIN MENU"].into_iter().enumerate() {
            let y = 206.0 + i as f32 * 28.0;
            if i == row {
                page.fill([84.0, y - 13.0, 428.0, y + 13.0], Color32::from_white_alpha(170));
            }
            page.text(256.0, y, Align2::CENTER_CENTER, name, 16.0, if i == row { Color32::BLACK } else { Color32::WHITE });
        }
    }
}
