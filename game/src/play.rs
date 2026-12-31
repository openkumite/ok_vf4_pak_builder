//! The game from its title on: the main menu, the character select, Arcade, VS, Free and Command Training, the pause
//! and the results. A command line that ends (`--frames`, `--shot`) without `--pads` starts the fight it describes at
//! once: `--player AKI --opponent LAU --stage ARE`, `--training`, `--command-training`, `--cpu`, `--vs`; `--p1 SCRIPT`,
//! `--p2 SCRIPT` (`r*30,p,n*40`: l r u d g p k n held for so many frames); `--trace` logs every frame as JSON; or it
//! shows `--menu PATH` (`main`, `Training/Free`) or `--title`.
use crate::front::{arg, melee::Four, stream_music, stream_track, Loaded, Loader, Scene};
use crate::gpu::{Camera, Renderer};
use crate::menu::{Front, Selection};
use crate::rules::{self as vf4, fight::Buttons, menu::ROSTER};
use crate::{art, note};
use anyhow::{Context, Result};
use glam::Vec3;
use kumite_sdk::ui::{pos2, Align2, Color32, FontId, Painter, Rect, Texture};
use kumite_sdk::{button, Input, Key};
use ok_pak_assets::sound::{Sound, Track};
use std::path::{Path, PathBuf};

mod party;

fn play_music(track: Option<&Track>) {
    let path = track.map(|t| t.file.to_string_lossy().into_owned());
    kumite_sdk::music_file(track.zip(path.as_deref()).map(|(t, path)| kumite_sdk::MusicFile { path, gain: t.gain, looped: t.looped, start: t.start, loop_at: t.loop_at }));
}

fn play_sound(s: &Sound) {
    let path = s.file.to_string_lossy();
    kumite_sdk::sound_file(kumite_sdk::SoundFile { path: &path, volume: s.volume, speed: s.speed, voice: s.voice, loop_at: s.loop_at });
}

fn cue(file: Option<PathBuf>) {
    if let Some(file) = file {
        play_sound(&Sound { file, volume: 1.0, speed: 1.0, voice: None, loop_at: None });
    }
}

/// SLUS-20616, loGetKeyMapOnce (0x193b20): Square guards, Cross and Triangle punch, Circle kicks, and each shoulder is
/// a chord of them.
fn buttons(pad: u16) -> Buttons {
    let [square, triangle, cross, circle] = button::ATTACKS;
    let [l1, l2, r1, r2] = button::SHOULDERS;
    let has = |any: u16| pad & any != 0;
    Buttons {
        left: has(button::LEFT),
        right: has(button::RIGHT),
        up: has(button::UP),
        down: has(button::DOWN),
        g: has(square | l1 | l2 | r2),
        p: has(cross | triangle | l1 | l2 | r1),
        k: has(circle | l2 | r1 | r2),
    }
}

/// `r*30,p,n*40`: per token the buttons held (l r u d g p k; n none) for so many frames.
fn script(s: &str) -> Vec<Buttons> {
    let mut out = Vec::new();
    for tok in s.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let (keys, n) = tok.split_once('*').map_or((tok, 1), |(k, n)| (k, n.parse().unwrap_or(1)));
        let has = |c: char| keys.contains(c);
        let b = Buttons { left: has('l'), right: has('r'), up: has('u'), down: has('d'), g: has('g'), p: has('p'), k: has('k') };
        out.extend(std::iter::repeat_n(b, n));
    }
    out
}

/// Guard is the menus' cancel, every other button their confirmation.
fn back(key: Key) -> bool {
    matches!(key, Key::Back | Key::Button(0))
}
fn confirm(key: Key) -> bool {
    matches!(key, Key::Start | Key::Button(1..))
}
fn step(key: Key) -> (i32, i32) {
    match key {
        Key::Left => (-1, 0),
        Key::Right => (1, 0),
        Key::Up => (0, -1),
        Key::Down => (0, 1),
        _ => (0, 0),
    }
}

/// The title screen until a button; then 30 frames of its fade.
struct Title {
    picture: Option<Texture>,
    leaving: Option<u32>,
}

pub struct Play {
    root: PathBuf,
    args: Vec<String>,
    /// A command line's run: the fight at once, and its end is the end.
    run: bool,
    /// Its picture alone, `--menu` or `--title`.
    still: bool,
    title: Option<Title>,
    menu: Front,
    menu_active: bool,
    /// The fight being loaded, and the training to go on with.
    loading: Option<(Option<Loader>, Option<vf4::training::Training>)>,
    loading_picture: Option<Texture>,
    loading_since: u32,
    /// Ticks until its next step: the picture sets it to none.
    waits: u32,
    scene: Option<Box<Scene>>,
    /// A match of four, in the scene's place.
    four: Option<Box<Four>>,
    fight_args: Vec<String>,
    scripts: [Vec<Buttons>; 2],
    /// Ticks since the start, and since the fight's.
    ticks: u32,
    steps: usize,
    /// The pads' buttons held since a menu: they do nothing in the fight until pressed again.
    blocked: [u16; 4],
    before: [u16; 4],
    versus: bool,
    /// Who enters before the next fight: not the winner of Arcade's last one.
    enter: [bool; 2],
    vs_session: vf4::versus::Versus,
    vs_profiles: [usize; 2],
    arcade: Option<vf4::arcade::Arcade>,
    pause: vf4::pause::Pause,
    /// Four at this computer, or online: it has the pads, not the menus.
    party: Option<Box<party::Party>>,
}

impl Play {
    pub fn new(root: &Path, args: &[String]) -> Result<Self> {
        let has = |name: &str| args.iter().any(|a| a == name);
        let mut menu = Front::load(root)?;
        if let Some(path) = arg(args, "--menu").filter(|p| p != "main") {
            menu.select_path(&path)?;
        }
        let run = (has("--frames") || has("--shot")) && !has("--pads") && !has("--online");
        let still = run && (has("--menu") || has("--title"));
        let mut play = Self {
            root: root.to_path_buf(),
            args: args.to_vec(),
            run,
            still,
            title: None,
            menu,
            menu_active: has("--menu"),
            loading: None,
            loading_since: 0,
            loading_picture: art::texture(&root.join("ui/scroll/nowloading2.png"), |_| {}),
            waits: 0,
            scene: None,
            four: None,
            fight_args: Vec::new(),
            scripts: ["--p1", "--p2"].map(|n| arg(args, n).map(|s| script(&s)).unwrap_or_default()),
            ticks: 0,
            steps: 0,
            blocked: [0; 4],
            before: [0; 4],
            versus: false,
            enter: [true; 2],
            vs_session: Default::default(),
            vs_profiles: [0, 1],
            arcade: None,
            pause: Default::default(),
            party: None,
        };
        if run && !still {
            play.start_fight(args.to_vec());
            play.waits = 0;
        } else if has("--online") {
            play.open_menu();
            play.open_online()?;
        } else if !has("--menu") {
            play.open_title();
        }
        Ok(play)
    }

    fn open_title(&mut self) {
        self.menu_active = false;
        self.title = Some(Title { picture: art::texture(&self.root.join("ui/title.png"), |_| {}), leaving: None });
        play_music(None);
    }

    fn json(&self, file: &str) -> Result<serde_json::Value> {
        serde_json::from_slice(&kumite_fs::read(&self.root.join(file))?).with_context(|| file.to_owned())
    }

    fn start_arcade(&mut self, player: &str, action: u8) -> Result<()> {
        // (the first course is any of the four: by how long the player took to get here)
        let course = match arg(&self.args, "--arcade-course").filter(|_| action == 0) {
            Some(s) => s.parse()?,
            None if action == 0 => (self.ticks & 3) as usize,
            None => usize::from(action - 1),
        };
        let difficulty = arg(&self.args, "--difficulty").map(|s| s.parse()).transpose()?.unwrap_or(2);
        self.arcade = Some(vf4::arcade::Arcade::new(&self.json("gameplay/arcade.json")?, &vf4::manifest(&self.root)?, &self.json("gameplay/stages.json")?, player, course, difficulty)?);
        self.start_arcade_bout([true; 2])
    }

    fn start_arcade_bout(&mut self, enter: [bool; 2]) -> Result<()> {
        let a = self.arcade.as_mut().context("Arcade not started")?;
        let b = a.bout().context("Arcade has no next fight")?;
        let time = arg(&self.args, "--round-time").unwrap_or_else(|| "30".into());
        let mut args: Vec<String> = ["--cpu", "--round-time", &time, "--player", &a.player, "--opponent", &b.opponent, "--stage", &b.stage].map(String::from).into();
        args.extend(["--cpu-rank".into(), b.rank.to_string(), "--cpu-chapter".into(), a.chapter().to_string(), "--cpu-level".into(), a.difficulty.to_string()]);
        if a.slow_dural_music() {
            args.push("--slow-dural".into());
        }
        note!("Arcade course {} fight {}: {} vs {} on {}, CPU rank {}", a.course, a.chapter() + 1, a.player, b.opponent, b.stage, b.rank);
        a.begin_bout();
        self.start_fight(args);
        self.enter = enter;
        Ok(())
    }

    fn start_fight(&mut self, args: Vec<String>) {
        self.load_fight(args, None);
    }

    fn load_fight(&mut self, args: Vec<String>, training: Option<vf4::training::Training>) {
        self.pause = Default::default();
        self.enter = [true; 2];
        self.vs_session.rematch();
        // (the previous fight goes first: a character select must not keep two sets of models)
        (self.scene, self.four) = (None, None);
        self.fight_args = args;
        (self.loading, self.waits, self.loading_since) = (Some((None, training)), 2, self.ticks);
    }

    /// One step of the loading, for a picture between two; all of it for a command line's run.
    fn load(&mut self, r: &Renderer) -> Result<()> {
        let Some((loader, training)) = &mut self.loading else { return Ok(()) };
        if loader.is_none() {
            *loader = Some(Loader::new(&self.fight_args)?);
        }
        let Some(loader) = loader else { return Ok(()) };
        let loaded = loop {
            match loader.step(r, &self.root)? {
                Some(loaded) => break loaded,
                None if self.run => {}
                None => {
                    self.waits = 2;
                    return Ok(());
                }
            }
        };
        let training = training.take();
        self.loading = None;
        self.versus = self.fight_args.iter().any(|a| a == "--vs");
        let mut scene = match loaded {
            Loaded::Two(scene) => scene,
            Loaded::Four(four) => {
                play_music(four.music.as_ref());
                self.four = Some(four);
                self.begin();
                return Ok(());
            }
        };
        if self.arcade.is_some() || self.versus {
            let seed = arg(&self.fight_args, "--seed").map(|s| s.parse()).transpose().context("--seed needs a number")?.unwrap_or(self.ticks);
            scene.fight.enter(&scene.setup, self.enter, seed);
            scene.aim(true);
        }
        if training.is_some() {
            scene.training = training;
        }
        play_music(scene.music.as_ref());
        self.scene = Some(scene);
        self.begin();
        Ok(())
    }

    /// The loaded match takes the pads.
    fn begin(&mut self) {
        kumite_sdk::share_keyboard(self.versus);
        kumite_sdk::release_keys();
        self.menu_active = false;
        // (the character select stays in the picture until here)
        self.menu.selection = None;
        self.steps = 0;
    }

    fn leave_fight(&mut self) {
        self.pause = Default::default();
        self.vs_session = Default::default();
        (self.scene, self.four) = (None, None);
        self.arcade = None;
        self.open_menu();
    }

    fn open_menu(&mut self) {
        self.menu_active = true;
        kumite_sdk::share_keyboard(false);
        kumite_sdk::release_keys();
        let sounds = self.json("gameplay/sounds.json").unwrap_or_default();
        let index = self.menu.main_config["music_stream"].as_u64().unwrap_or(41) as usize;
        play_music(stream_track(&self.root, &sounds, index, true).as_ref());
    }

    fn select(&mut self, action: u8) {
        kumite_sdk::share_keyboard(action == 6);
        self.menu.selection = Some(Selection::new(action, self.menu.now));
    }

    fn reselect(&mut self) {
        let action = self.scene.as_ref().map_or(6, |s| {
            if s.command.is_some() {
                7
            } else if s.training.is_some() {
                8
            } else {
                6
            }
        });
        self.leave_fight();
        self.select(action);
        for (i, key) in ["--player", "--opponent"].into_iter().enumerate() {
            if let (Some(code), Some(selection)) = (arg(&self.fight_args, key), &mut self.menu.selection)
                && let Some(slot) = ROSTER.iter().position(|&s| s == code)
            {
                let mut slots = selection.slots;
                slots[i] = slot;
                selection.place(slots);
            }
        }
    }

    fn command_demo(&self) -> bool {
        self.scene.as_ref().and_then(|s| s.command.as_ref()).is_some_and(|c| c.page == vf4::command::Page::Demo)
    }

    fn training_active(&self) -> bool {
        self.scene.as_ref().is_some_and(|s| s.training.as_ref().is_some_and(|t| t.active()) || s.command.as_ref().is_some_and(|c| c.paused()))
    }

    /// A menu has the pads, not the fight.
    fn choosing(&self) -> bool {
        (self.scene.is_none() && self.four.is_none())
            || self.pause.active()
            || self.training_active()
            || self.vs_session.showing_result
            || self.arcade.as_ref().is_some_and(|a| a.state() != vf4::arcade::State::Fighting)
            || self.command_demo()
    }

    fn training_key(&mut self, key: Key) {
        use vf4::training::{Action, Input};
        let input = match key {
            Key::Start => Input::Start,
            _ if back(key) => Input::Back,
            _ if confirm(key) => Input::Confirm,
            Key::Up | Key::Down => Input::Vertical(step(key).1),
            _ => Input::Horizontal(step(key).0),
        };
        let Some(s) = self.scene.as_mut() else { return };
        if let Some(command) = &mut s.command {
            match command.input(input) {
                Some(vf4::command::Action::CharacterSelect) => self.reselect(),
                Some(vf4::command::Action::MainMenu) => self.leave_fight(),
                None => {}
            }
            return;
        }
        let Some(t) = &mut s.training else { return };
        t.refresh_position_state(&s.fight);
        let looks = |t: &vf4::training::Training| (t.page, t.selected, t.state, t.reaction, t.input_display, t.files.page, t.files.selected, t.files.key, t.files.comment.clone());
        let before = looks(t);
        let action = t.input(input);
        if before != looks(t) || action.is_some() {
            cue(self.menu.training_sound(match input {
                Input::Start | Input::Back => "back",
                Input::Confirm => "confirm",
                Input::Vertical(_) | Input::Horizontal(_) => "move",
            }));
        }
        match action {
            Some(Action::SaveFiles) => {
                let mut save = crate::save::Saved::load();
                save.vf4_actions.clone_from(&t.files.saved);
                if !save.save() {
                    note!("the Action Files could not be saved");
                }
            }
            Some(Action::CharacterSelect) => self.reselect(),
            Some(Action::MainMenu) => self.leave_fight(),
            Some(action @ (Action::Record(_) | Action::Playback(..))) => {
                t.recorder.stop();
                match action {
                    Action::Record(slot) => {
                        t.slot_comments[slot].clear();
                        t.recorder.selected = slot;
                        t.recorder.start_record(&s.setup, &mut s.fight, &mut s.vf4cam, t.ring);
                    }
                    Action::Playback(slot, continuous) => {
                        t.recorder.selected = slot;
                        t.recorder.start_play(&s.setup, &mut s.fight, &mut s.vf4cam, t.ring, continuous);
                    }
                    _ => {}
                }
                t.input_history = Default::default();
                if let Some(c) = &s.vf4cam {
                    (s.camera.eye, s.camera.target) = (c.eye, c.target);
                }
            }
            Some(Action::Position(command)) => {
                t.position(command, &s.setup, &mut s.fight, &mut s.vf4cam);
                match &s.vf4cam {
                    None => s.aim(true),
                    Some(c) => (s.camera.eye, s.camera.target) = (c.eye, c.target),
                }
            }
            Some(Action::Ring(ring)) => {
                let mut settings = t.clone();
                settings.changed_ring();
                let mut args = self.fight_args.clone();
                let code = format!("TRA{}", ring + 1);
                if let Some(at) = args.iter().position(|s| s == "--stage").filter(|&i| i + 1 < args.len()) {
                    args[at + 1] = code;
                } else {
                    args.extend(["--stage".into(), code]);
                }
                self.load_fight(args, Some(settings));
            }
            None => {}
        }
    }

    /// The character select. `side`: whose key it is.
    fn select_key(&mut self, side: usize, key: Key) -> Result<()> {
        let (x, y) = step(key);
        let now = self.menu.now;
        let sounds = ["selector_move", "selector_confirm"].map(|c| self.menu.menu_sound(c));
        let [moved, chosen] = sounds;
        let Some(s) = self.menu.selection.as_mut().filter(|s| s.over.is_none()) else { return Ok(()) };
        if s.action == 6 {
            // Each player's profile menu is their own, and only their own pad works it.
            if let Some(row) = s.menus[side] {
                if back(key) {
                    s.close_menu(side, now);
                } else if y != 0 {
                    s.menus[side] = Some((row as i32 + y).clamp(0, 1) as usize);
                } else if confirm(key) {
                    if row == 0 {
                        self.menu.profiles.switch(side, s.slots);
                    } else {
                        self.menu.selection = None;
                    }
                }
                return Ok(());
            }
            if key == Key::Back {
                s.select_button(side, now);
                return Ok(());
            }
            if !s.ready[side] {
                let slot = vf4::menu::select_move(s.slots[side], x, y);
                if slot != s.slots[side] {
                    s.slots[side] = slot;
                    s.motion.moved(side, slot, x, y);
                    cue(moved);
                    self.menu.profiles.moved(side, s.slots);
                }
                // All three attack/guard buttons decide in the retail
                // character selector, including Square/Guard.
                if matches!(key, Key::Start | Key::Button(_)) {
                    s.decide(side);
                    cue(chosen);
                }
            }
            if s.remaining_frames(now) == Some(0) {
                (0..2).for_each(|side| s.decide(side));
            }
            if s.ready == [true; 2] {
                s.finish();
            }
            return Ok(());
        }
        // (every button decides here too: Back alone cancels)
        if key == Key::Back {
            if s.side == 1 {
                s.side = 0;
                s.motion.arrive(0, s.slots[0]);
            } else {
                self.menu.selection = None;
                self.menu.enter_main();
                cue(self.menu.menu_sound("submenu"));
            }
        } else if (x, y) != (0, 0) {
            let slot = vf4::menu::select_move(s.slots[s.side], x, y);
            if slot != s.slots[s.side] {
                s.slots[s.side] = slot;
                s.motion.moved(s.side, slot, x, y);
                cue(moved);
            }
        } else {
            cue(chosen);
            s.decide(s.side);
            if s.side == 0 && !matches!(s.action, 0..=4 | 7) {
                s.side = 1;
                s.motion.arrive(1, s.slots[1]);
            } else {
                s.finish();
            }
        }
        Ok(())
    }

    /// The fight whose characters are chosen.
    fn launch(&mut self) -> Result<()> {
        let Some(s) = &self.menu.selection else { return Ok(()) };
        let [player, opponent] = s.slots.map(|slot| ROSTER[slot]);
        let last = arg(&self.fight_args, "--stage");
        let stage = vf4::menu::random_arena(kumite_sdk::random(), last.as_deref());
        match s.action {
            action @ 0..=4 => return self.start_arcade(player, action),
            6 => {
                self.vs_profiles = std::array::from_fn(|side| self.menu.profiles.selected(side, s.slots[side]));
                self.start_fight(["--player", player, "--opponent", opponent, "--stage", stage, "--vs"].map(String::from).into());
            }
            7 => self.start_fight(["--player", player, "--command-training"].map(String::from).into()),
            action => {
                let (stage, mode) = if action == 8 { ("TRA1", "--training") } else { (stage, "--vs") };
                self.start_fight(["--player", player, "--opponent", opponent, "--stage", stage, mode].map(String::from).into());
            }
        }
        Ok(())
    }

    fn menu_key(&mut self, side: usize, key: Key) -> Result<()> {
        use vf4::menu::Action;
        if self.menu.selection.is_some() {
            return self.select_key(side, key);
        }
        let (_, y) = step(key);
        let front = &mut self.menu;
        if !front.main_ready(y != 0) {
            return Ok(());
        }
        if key == Key::Right && front.menu.current().action == Some(6) {
            cue(front.menu_sound("confirm"));
            self.open_party();
            return Ok(());
        }
        let before = (front.menu.current().name.clone(), front.menu.current().title);
        front.notice = None;
        let action = if back(key) {
            front.menu.back()
        } else if confirm(key) {
            front.menu.confirm()
        } else {
            if y != 0 {
                front.menu.move_cursor(y);
            }
            Action::None
        };
        let sound = match action {
            Action::Title => Some("submenu"),
            Action::Launch(_) => Some("confirm"),
            Action::None if before.1 != front.menu.current().title => Some("submenu"),
            Action::None if before.0 != front.menu.current().name => Some("move"),
            _ => None,
        };
        cue(sound.and_then(|c| front.menu_sound(c)));
        front.sync_main();
        match action {
            Action::Launch(7) if !kumite_fs::exists(&self.root.join("gameplay/command_training.json")) => {
                front.notice = Some("Convert your VF4 disc again to use Command Training.".to_owned());
            }
            Action::Title | Action::Launch(0..=4 | 6..=8) => front.hide_main(action),
            Action::Launch(_) => front.notice = Some("This mode is still being implemented.".to_owned()),
            Action::None => {}
        }
        Ok(())
    }

    fn key(&mut self, side: usize, key: Key) -> Result<()> {
        use vf4::arcade::State;
        if let Some(title) = &mut self.title {
            if key == Key::Back {
                kumite_sdk::exit("");
            } else if matches!(key, Key::Start | Key::Button(_)) && title.leaving.is_none() {
                title.leaving = Some(0);
                cue(self.menu.menu_sound("mask"));
            }
            return Ok(());
        }
        if self.menu_active {
            if let Err(e) = self.menu_key(side, key) {
                self.refused(&e);
            }
            return Ok(());
        }
        if self.vs_session.showing_result {
            use vf4::versus::Action;
            match key {
                Key::Up | Key::Down => self.vs_session.move_cursor(step(key).1),
                _ if confirm(key) => match self.vs_session.action() {
                    Action::Rematch => self.start_fight(self.fight_args.clone()),
                    Action::CharacterSelect => self.reselect(),
                    Action::MainMenu => self.leave_fight(),
                },
                _ => {}
            }
            return Ok(());
        }
        if self.training_active() || self.command_demo() {
            self.training_key(key);
            return Ok(());
        }
        if self.pause.active() {
            use vf4::pause::{Destination, Input};
            let input = match key {
                Key::Start => Input::Start,
                _ if back(key) => Input::Back,
                _ if confirm(key) => Input::Confirm,
                Key::Up | Key::Down => Input::Vertical(step(key).1),
                _ => return Ok(()),
            };
            match self.pause.input(input) {
                Some(Destination::CharacterSelect) => self.reselect(),
                Some(_) => self.leave_fight(),
                None => {}
            }
            return Ok(());
        }
        if matches!(key, Key::Start | Key::Button(_)) {
            match self.arcade.as_ref().map(|a| a.state()) {
                Some(State::Continue { .. }) => {
                    if let Some(a) = self.arcade.as_mut() {
                        a.retry();
                    }
                    return self.start_arcade_bout([true, false]);
                }
                Some(State::Cleared | State::GameOver) => {
                    self.leave_fight();
                    return Ok(());
                }
                _ => {}
            }
        }
        if key == Key::Start
            && let Some(e) = self.scene.as_mut().and_then(|s| s.fight.entrance.as_mut())
        {
            e.skip();
        } else if matches!(key, Key::Start | Key::Back) {
            self.stop();
        }
        Ok(())
    }

    /// The fight's menu.
    fn stop(&mut self) {
        let Some(s) = &mut self.scene else { return };
        if self.arcade.as_ref().is_some_and(|a| a.state() != vf4::arcade::State::Fighting) {
            return;
        }
        if let Some(c) = &mut s.command {
            c.open();
        } else if let Some(t) = &mut s.training {
            t.open();
        } else {
            self.pause.open(self.versus);
        }
    }

    fn refused(&mut self, e: &anyhow::Error) {
        note!("{e:#}");
        self.arcade = None;
        self.menu.notice = Some(format!("Could not load the fight: {e:#}"));
    }

    pub fn tick(&mut self, r: &Renderer, input: &Input) -> Result<()> {
        self.ticks = self.ticks.wrapping_add(1);
        self.menu.now = f64::from(self.ticks) / 60.0;
        if self.still {
            return Ok(());
        }
        self.waits = self.waits.saturating_sub(1);
        if self.waits == 0 && self.loading.is_some() {
            match self.load(r) {
                Err(e) if !self.run => {
                    self.loading = None;
                    self.party = None;
                    self.refused(&e);
                    self.open_menu();
                    self.menu.selection = None;
                }
                done => done?,
            }
        }
        if self.party.is_some() {
            return self.party_tick(input);
        }
        let mut pads = input.pads;
        if self.loading.is_none() {
            for &(side, key) in input.keys.iter().filter(|(side, _)| *side < 2) {
                let was = self.choosing();
                self.key(usize::from(side), key)?;
                // (never the rest of a chord to a new fight or menu)
                if self.choosing() != was || self.loading.is_some() {
                    break;
                }
            }
            // cmtrCpudemoDisp (0x328958): L2/R2 cycle the demonstrations.
            if self.command_demo() {
                let new = (pads[0] & !self.before[0]) | (pads[1] & !self.before[1]);
                for (shoulder, key) in [(button::SHOULDERS[1], Key::Left), (button::SHOULDERS[3], Key::Right)] {
                    if new & shoulder != 0 {
                        self.training_key(key);
                    }
                }
            }
            if input.blurred && !self.choosing() {
                self.stop();
            }
        }
        self.before = pads;
        let choosing = self.choosing() || self.loading.is_some();
        self.block(&mut pads, choosing);
        if self.loading.is_some() {
            return Ok(());
        }
        if self.title.is_some() {
            self.title_tick();
        } else if self.menu_active {
            self.menu_tick();
        } else if self.four.is_some() {
            self.four_tick(pads.map(buttons));
        } else if self.scene.is_some() {
            self.fight_tick([pads[0], pads[1]].map(buttons))?;
        }
        Ok(())
    }

    /// What a menu's (`choosing`) buttons still held do not do in the fight.
    fn block(&mut self, pads: &mut [u16; 4], choosing: bool) {
        for (pad, blocked) in pads.iter_mut().zip(&mut self.blocked) {
            // (a direction held on is the player's: only the buttons wait)
            let held = *pad & !(button::UP | button::DOWN | button::LEFT | button::RIGHT);
            *blocked = if choosing { held } else { *blocked & held };
            *pad &= !*blocked;
        }
    }

    fn title_tick(&mut self) {
        // mainsel_mode_mask: a 30-frame fade, then MainSel's own
        // entrance and sound. Repeated input cannot restart it.
        let Some(leaving) = self.title.as_mut().and_then(|t| t.leaving.as_mut()) else { return };
        *leaving += 1;
        if *leaving < 30 {
            return;
        }
        self.title = None;
        let direct = ["--direct", "--training", "--command-training", "--command-demo", "--cpu", "--vs", "--player"];
        if self.args.iter().any(|a| direct.contains(&a.as_str())) {
            self.start_fight(self.args.clone());
            return;
        }
        self.menu.enter_main();
        cue(self.menu.menu_sound("open"));
        self.open_menu();
    }

    fn menu_tick(&mut self) {
        if self.menu.step()
            && let Err(e) = self.launch()
        {
            self.refused(&e);
            self.menu.selection = None;
        }
        let (sounds, action) = self.menu.main_events();
        sounds.into_iter().for_each(|file| cue(Some(file)));
        match action {
            Some(vf4::menu::Action::Title) => return self.open_title(),
            Some(vf4::menu::Action::Launch(action)) => self.select(action),
            _ => {}
        }
        if self.menu.selection.as_ref().and_then(|s| s.remaining_frames(self.menu.now)) == Some(0)
            && let Err(e) = self.select_key(0, Key::Start)
        {
            self.refused(&e);
        }
    }

    fn four_tick(&mut self, pads: [Buttons; 4]) {
        let Some(four) = self.four.as_mut().filter(|_| !self.pause.active()) else { return };
        four.step(pads);
        four.sounds.iter().for_each(play_sound);
    }

    fn fight_tick(&mut self, pads: [Buttons; 2]) -> Result<()> {
        use vf4::arcade::State;
        // (Command Training's own clock goes on under its pages)
        let command = self.scene.as_ref().is_some_and(|s| s.command.is_some());
        if self.pause.active() || (self.training_active() && !command) || self.vs_session.showing_result {
            return Ok(());
        }
        let Some(s) = &mut self.scene else { return Ok(()) };
        if let Some(a) = &mut self.arcade {
            if a.state() != State::Fighting {
                let previous = a.state();
                a.continue_frame();
                if previous != State::GameOver && a.state() == State::GameOver {
                    play_music(stream_music(&self.root, &s.sound_ids, 0x35c, false).as_ref());
                    // gameover_init_wait requests sound 0x3b9,
                    // SE_SYSTEM set 1 sequence 18 (announcer).
                    cue(s.se_file("SE_SYSTEM", 1, 18));
                }
                if let Some(h) = &mut s.hud {
                    h.arcade = Some(a.state());
                }
                if a.return_to_menu() {
                    self.leave_fight();
                }
                return Ok(());
            }
            if s.fight.phase == vf4::fight::Phase::Fight {
                a.fight_frame();
            }
        }
        let scripted = |i: usize| self.scripts[i].get(self.steps).copied();
        let p2 = if self.versus && !self.run { pads[1] } else { scripted(1).unwrap_or_default() };
        s.step([scripted(0).unwrap_or(pads[0]), p2]);
        s.sounds.iter().for_each(play_sound);
        if self.args.iter().any(|a| a == "--trace") {
            // (a line of the log holds 2000 characters)
            for (i, part) in s.trace(self.steps).to_string().as_bytes().chunks(1900).enumerate() {
                note!("TRACE{} {}", if i == 0 { ":" } else { "+" }, String::from_utf8_lossy(part));
            }
        }
        self.steps += 1;
        if s.fight.phase == vf4::fight::Phase::Over && !self.run {
            if self.versus {
                let [player, opponent] = [("--player", "AKI"), ("--opponent", "LAU")].map(|(n, other)| arg(&self.fight_args, n).unwrap_or_else(|| other.into()).to_uppercase());
                self.menu.record_vs([&player, &opponent], self.vs_profiles, s.fight.winner);
                self.vs_session.finish(s.fight.winner);
            }
            if let Some(a) = &mut self.arcade {
                a.finish_match(s.fight.winner == Some(0));
                if matches!(a.state(), State::Continue { .. }) {
                    play_music(stream_music(&self.root, &s.sound_ids, 0x359, false).as_ref());
                }
                if let Some(h) = &mut s.hud {
                    h.arcade = Some(a.state());
                }
            }
        }
        if self.arcade.as_ref().is_some_and(|a| a.state() == State::NextBout) {
            self.start_arcade_bout([false, true])?;
        }
        Ok(())
    }

    pub fn draw(&mut self, r: &mut Renderer, size: [f32; 2]) -> Result<()> {
        let p = Painter::new(size);
        let nothing = Camera::new(Vec3::ZERO, Vec3::Z, 1.0);
        if self.loading.is_some() {
            r.render_with(&nothing, &[], &[], &[], None, &[], None)?;
            draw_loading(&p, self.loading_picture.as_ref(), self.ticks.wrapping_sub(self.loading_since));
            self.waits = 0;
        } else if self.party.is_some() && self.scene.is_none() && self.four.is_none() {
            r.render_with(&nothing, &[], &[], &[], None, &[], None)?;
            self.draw_party(&p);
        } else if let Some(title) = &self.title {
            r.render_with(&nothing, &[], &[], &[], None, &[], None)?;
            title.draw(&p);
        } else if self.menu_active {
            r.render_with(&nothing, &[], &[], &[], None, &[], None)?;
            self.menu.draw(&p);
        } else if let Some(four) = &mut self.four {
            four.draw(r)?;
            four.overlay(&p, self.party.as_ref().map_or_else(|| ["1P", "2P", "3P", "4P"].map(String::from), |p| p.names()));
            self.draw_party(&p);
        } else if let Some(s) = &mut self.scene {
            let training = s.training.as_ref();
            let show = !self.vs_session.showing_result && !training.is_some_and(|t| t.active());
            s.draw(r)?;
            s.overlay(&p, show);
            if self.run {
            } else if self.party.is_some() {
                self.draw_party(&p);
            } else if self.vs_session.showing_result {
                self.menu.draw_vs_result(&p, &self.vs_session);
            } else if let Some(training) = &s.training {
                self.menu.draw_training(&p, training);
            } else {
                self.menu.draw_pause(&p, self.pause);
            }
        }
        p.show();
        Ok(())
    }
}

/// Black, as between the original's character select and its fight. A load that lasts gets the original's picture,
/// where and as loadmask_sprite_draw_mode_ctrl (0x1eb020) fades it in.
fn draw_loading(p: &Painter, picture: Option<&Texture>, ticks: u32) {
    p.rect_filled(p.screen, 0.0, Color32::BLACK);
    let v = art::fit(p.screen);
    let at = |x: f32, y: f32| pos2(v.left() + v.width() * x / 512.0, v.top() + v.height() * y / 480.0);
    let alpha = (ticks.saturating_sub(48) * 8).min(255) as u8;
    if let Some(t) = picture.filter(|_| alpha > 0) {
        p.image(t.id(), Rect::from_min_max(at(248.0, 360.0), at(504.0, 424.0)), art::WHOLE, Color32::from_white_alpha(alpha));
    }
}

impl Title {
    /// ui/title.png (DSP_LOGO's title layout on its 640 x 448 screen) 4:3 on black, the release stage's mark at its
    /// lower right.
    fn draw(&self, p: &Painter) {
        p.rect_filled(p.screen, 0.0, Color32::BLACK);
        let v = art::fit(p.screen);
        if let Some(t) = &self.picture {
            p.image(t.id(), v, art::WHOLE, Color32::WHITE);
        }
        let at = pos2(v.left() + v.width() * 598.0 / 640.0, v.top() + v.height() * 436.0 / 448.0);
        p.text(at, Align2::RIGHT_BOTTOM, "ALPHA", FontId::proportional(v.height() * 18.0 / 448.0), Color32::from_rgb(222, 214, 96));
        let fade = self.leaving.unwrap_or(0) as f32 / 30.0;
        p.rect_filled(p.screen, 0.0, Color32::from_black_alpha((fade * 255.0) as u8));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evolution_default_bindings_match_the_ps2() {
        // P, K and G in the translated pad at 0x74cc40, SLUS-20616 (C9DEF513).
        let [square, triangle, cross, circle] = button::ATTACKS;
        let [l1, l2, r1, r2] = button::SHOULDERS;
        for (pad, mask) in [(triangle, 0x10), (cross, 0x10), (square, 0x80), (circle, 0x20), (l1, 0x90), (l2, 0xb0), (r1, 0x30), (r2, 0xa0)] {
            assert_eq!(buttons(pad), Buttons { g: mask & 0x80 != 0, p: mask & 0x10 != 0, k: mask & 0x20 != 0, ..Default::default() }, "{pad:#x}");
        }
        assert_eq!(buttons(button::LEFT | button::UP), Buttons { left: true, up: true, ..Default::default() });
    }

    #[test]
    fn guard_cancels_and_the_other_buttons_confirm() {
        assert!(back(Key::Back) && back(Key::Button(0)) && !back(Key::Start));
        assert!(confirm(Key::Start) && (1..4).all(|b| confirm(Key::Button(b))) && !confirm(Key::Button(0)) && !confirm(Key::Up));
    }

    #[test]
    fn a_script_holds_its_buttons() {
        let s = script("r*2,gp,n");
        assert_eq!(s.len(), 4);
        assert!(s[1].right && s[2].g && s[2].p && s[3] == Buttons::default());
    }
}
