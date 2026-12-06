use serde::{Deserialize, Serialize};

use crate::game::{Action, Error, Player, TnEGame};

#[derive(Debug, Serialize, Deserialize)]
pub struct HistoryBuffer {
    pub history: Vec<TnEGame>,
}

impl HistoryBuffer {
    pub fn new() -> Self {
        Self {
            history: vec![TnEGame::new()],
        }
    }

    pub fn push(&mut self, game: TnEGame) {
        self.history.push(game);
    }

    pub fn process(&mut self, action: Action) -> Result<(), Error> {
        let mut game = self.history.last().cloned().unwrap();
        game.process(action)?;
        self.push(game);
        Ok(())
    }

    pub fn save(&self, path: &str) -> Result<(), std::io::Error> {
        let file = std::fs::File::create(path)?;
        let mut writer = std::io::BufWriter::new(file);
        serde_json::to_writer_pretty(&mut writer, &self.history)?;
        Ok(())
    }

    #[cfg(feature = "game")]
    pub fn load(path: &str) -> Result<Self, std::io::Error> {
        let file = std::fs::File::open(path)?;
        let reader = std::io::BufReader::new(file);
        let history = serde_json::from_reader(reader)?;
        Ok(Self { history })
    }

    pub fn last_mut(&mut self) -> &mut TnEGame {
        self.history.last_mut().unwrap()
    }
}

/// A single-position snapshot for offline diagnosis.
///
/// The action log says what was played but not what the UI was showing or which
/// decision the engine was waiting on, so a stuck position is hard to reproduce
/// after the fact. A dump captures the whole `TnEGame` plus the interactive
/// state — whose seat, which mode is armed, what is selected — so it can be
/// reloaded headlessly with `inspect <file>`.
#[derive(Debug, Serialize, Deserialize)]
pub struct GameDump {
    pub game: TnEGame,
    pub human_seat: Player,
    #[serde(default)]
    pub self_play: bool,
    #[serde(default)]
    pub swap_mode: bool,
    #[serde(default)]
    pub catastrophe_mode: bool,
    #[serde(default)]
    pub pending_support: Option<u8>,
    #[serde(default)]
    pub selected: Option<String>,
    #[serde(default)]
    pub note: String,
}

impl GameDump {
    #[cfg(feature = "game")]
    pub fn save(&self, path: &str) -> Result<(), std::io::Error> {
        let file = std::fs::File::create(path)?;
        let mut writer = std::io::BufWriter::new(file);
        serde_json::to_writer_pretty(&mut writer, self)?;
        Ok(())
    }

    pub fn load(path: &str) -> Result<Self, std::io::Error> {
        let file = std::fs::File::open(path)?;
        let reader = std::io::BufReader::new(file);
        Ok(serde_json::from_reader(reader)?)
    }
}

#[cfg(test)]
mod dump_tests {
    use super::*;
    use crate::maps::MapSpec;

    /// The dump has to survive a round trip through JSON, because that is the
    /// whole point: a position that is stuck on screen must reload into an
    /// identical engine state so `inspect` diagnoses the same thing.
    #[test]
    fn dump_round_trips() {
        let game = MapSpec::default_map().start_game(4, 1234);
        let dump = GameDump {
            game: game.clone(),
            human_seat: crate::game::Player::Player2,
            self_play: false,
            swap_mode: false,
            catastrophe_mode: false,
            pending_support: Some(2),
            selected: Some("leader Blue".to_string()),
            note: "test".to_string(),
        };
        let json = serde_json::to_string(&dump).unwrap();
        let back: GameDump = serde_json::from_str(&json).unwrap();
        assert_eq!(back.game, game);
        assert_eq!(back.human_seat, crate::game::Player::Player2);
        assert_eq!(back.pending_support, Some(2));
        assert_eq!(back.selected.as_deref(), Some("leader Blue"));
    }
}
