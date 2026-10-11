//! Self-play replay buffer.
//!
//! One flat little-endian `f32` file. It is read once per training iteration by
//! NumPy straight off disk, so the layout is a plain array rather than anything
//! Python has to walk record by record.
//!
//! Record layout (REC_FLOATS `f32`):
//!
//! ```text
//! [ NFEAT features | NACT*4 slot indices | NACT policy | value[4] | win[4]
//!   | search_value[4] | own_score | to_play | n_actions | game_len
//!   | game_index ]
//! ```
//!
//! The slot indices are the four offsets into the policy head that
//! `features::slot_logit` sums, so the trainer never has to know the action
//! vocabulary — but the vocabulary is therefore frozen at record time, and a
//! checkpoint can only be trained against data recorded by the same feature
//! layout. `NFEAT` and `POLICY_OUT` go in the header so a mismatch is caught
//! before training rather than silently producing garbage.
//!
//! The policy target is truncated to the top `NACT` moves by visits and
//! renormalised. MCTS puts almost all of its mass on a handful of moves, so this
//! costs nothing measurable and it keeps a record under 1.5 kB.

use crate::features::NFEAT;
use std::io::{BufRead, Read, Write};

/// Moves kept per record.
pub const NACT: usize = 40;
pub const REC_FLOATS: usize = NFEAT + 4 * NACT + NACT + 4 + 4 + 4 + 1 + 1 + 1 + 1 + 1;

const MAGIC: &str = "TNERPLY";

pub struct ReplayWriter {
    w: std::io::BufWriter<std::fs::File>,
    pub count: u32,
}

impl ReplayWriter {
    pub fn create(path: &str) -> std::io::Result<Self> {
        let mut f = std::fs::File::create(path)?;
        let header = format!(
            "{MAGIC} 1 {NFEAT} {NACT} {} {} {} {}\n",
            crate::features::POLICY_OUT,
            crate::nn::H_TRUNK,
            crate::nn::H_VALUE,
            REC_FLOATS
        );
        f.write_all(header.as_bytes())?;
        Ok(ReplayWriter {
            w: std::io::BufWriter::with_capacity(1 << 20, f),
            count: 0,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn write(
        &mut self,
        rec: &[f32; REC_FLOATS],
    ) -> std::io::Result<()> {
        let mut bytes = Vec::with_capacity(REC_FLOATS * 4);
        for v in rec.iter() {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        self.w.write_all(&bytes)?;
        self.count += 1;
        Ok(())
    }

    pub fn finish(mut self) -> std::io::Result<u32> {
        self.w.flush()?;
        Ok(self.count)
    }
}

/// Field offsets inside one record.
pub mod off {
    use super::{NACT, NFEAT, REC_FLOATS};
    pub const FEAT: usize = 0;
    pub const SLOT: usize = NFEAT;
    pub const POLICY: usize = SLOT + 4 * NACT;
    pub const VALUE: usize = POLICY + NACT;
    pub const WIN: usize = VALUE + 4;
    /// The search's own value estimate per seat, the bootstrapping term for the
    /// TD(λ) target. Sits next to the Monte-Carlo `VALUE`/`WIN` outcome targets
    /// so the trainer can blend them without needing the board.
    pub const SEARCH_VALUE: usize = WIN + 4;
    pub const OWN_SCORE: usize = SEARCH_VALUE + 4;
    pub const TO_PLAY: usize = OWN_SCORE + 1;
    pub const N_ACTIONS: usize = TO_PLAY + 1;
    pub const GAME_LEN: usize = N_ACTIONS + 1;
    pub const GAME_INDEX: usize = GAME_LEN + 1;
    pub const END: usize = GAME_INDEX + 1;
    // Checked by a unit test; a `const _` here would be an unstable item.
    pub const CHECK: usize = END - REC_FLOATS;
}

fn bad(what: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, format!("bad {what} in replay header"))
}

/// Read a replay file into `(records, flat f32 data)`. Only used by tests and
/// `replay-stats`; the trainer uses `np.fromfile` on the same bytes.
pub fn read(path: &str) -> std::io::Result<(u32, Vec<f32>)> {
    let mut f = std::io::BufReader::new(std::fs::File::open(path)?);
    let mut line = String::new();
    f.read_line(&mut line)?;
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() < 7 || parts[0] != MAGIC {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("not a replay file: {line}"),
        ));
    }
    if parts[1].parse::<usize>().map_err(|_| bad("nfeat"))? != NFEAT
        || parts[2].parse::<usize>().map_err(|_| bad("nact"))? != NACT
        || parts[6].parse::<usize>().map_err(|_| bad("rec"))? != REC_FLOATS
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "replay file was recorded with a different layout",
        ));
    }
    let n = std::fs::metadata(path)?.len();
    let body = n - line.len() as u64;
    let count = (body / (REC_FLOATS * 4) as u64) as u32;
    let mut data = vec![0f32; count as usize * REC_FLOATS];
    let mut bytes = vec![0u8; body as usize];
    f.read_exact(&mut bytes)?;
    for (i, c) in bytes.chunks_exact(4).enumerate() {
        data[i] = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
    }
    Ok((count, data))
}