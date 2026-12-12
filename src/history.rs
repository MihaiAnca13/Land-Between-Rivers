use std::fs::File;
use std::io::{BufReader, BufWriter};

use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::game::{Action, Error, Player, Match};

#[derive(Debug, Serialize, Deserialize)]
pub struct Timeline {
    pub history: Vec<Match>,
}

impl Timeline {
    pub fn new() -> Self {
        Self {
            history: vec![Match::new()],
        }
    }

    pub fn push(&mut self, game: Match) {
        self.history.push(game);
    }

    pub fn try_step(&mut self, action: Action) -> Result<(), Error> {
        let mut next = self.history.last().cloned().unwrap();
        next.try_step(action)?;
        self.push(next);
        Ok(())
    }

    pub fn save(&self, path: &str) -> Result<(), std::io::Error> {
        write_json(path, &self.history)
    }

    #[cfg(feature = "game")]
    pub fn load(path: &str) -> Result<Self, std::io::Error> {
        Ok(Self {
            history: read_json(path)?,
        })
    }

    pub fn last_mut(&mut self) -> &mut Match {
        self.history.last_mut().unwrap()
    }
}

/// A single-position snapshot for offline diagnosis.
///
/// The action log says what was played but not what the UI was showing or which
/// decision the engine was waiting on, so a stuck position is hard to reproduce
/// after the fact. A dump captures the whole `Match` plus the interactive
/// state — whose seat, which mode is armed, what is selected — so it can be
/// reloaded headlessly with `inspect <file>`.
#[derive(Debug, Serialize, Deserialize)]
pub struct SaveFile {
    pub game: Match,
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

impl SaveFile {
    #[cfg(feature = "game")]
    pub fn save(&self, path: &str) -> Result<(), std::io::Error> {
        write_json(path, self)
    }

    pub fn load(path: &str) -> Result<Self, std::io::Error> {
        read_json(path)
    }
}

fn write_json<T: Serialize + ?Sized>(path: &str, value: &T) -> Result<(), std::io::Error> {
    let mut writer = BufWriter::new(File::create(path)?);
    serde_json::to_writer_pretty(&mut writer, value)?;
    Ok(())
}

fn read_json<T: DeserializeOwned>(path: &str) -> Result<T, std::io::Error> {
    Ok(serde_json::from_reader(BufReader::new(File::open(path)?))?)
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
        let dump = SaveFile {
            game: game.clone(),
            human_seat: Player::Player2,
            self_play: false,
            swap_mode: false,
            catastrophe_mode: false,
            pending_support: Some(2),
            selected: Some("leader Blue".to_string()),
            note: "test".to_string(),
        };
        let json = serde_json::to_string(&dump).unwrap();
        let back: SaveFile = serde_json::from_str(&json).unwrap();
        assert_eq!(back.game, game);
        assert_eq!(back.human_seat, Player::Player2);
        assert_eq!(back.pending_support, Some(2));
        assert_eq!(back.selected.as_deref(), Some("leader Blue"));
    }
}
