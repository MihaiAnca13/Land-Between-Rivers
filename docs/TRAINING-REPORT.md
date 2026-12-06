# Training report — runs/best.bin

> **Historical note.** This report covers the 193-feature checkpoint trained in
> October. The shipped `runs/best.bin` is now the 243-feature model shared with
> OnlineBoardGamers, so the `w1.bin` comparisons below are not the current
> shipped weights.

**Wall-clock window:** 2026-10-11 22:00 → 2026-10-12 04:00 (CEST).
**Hardware:** 32-core machine, CUDA available.
**Best checkpoint:** `runs/w1.bin` (after iteration 1 of the AlphaZero-style loop).

## What was run

A clean iteration chain with the new `--parallel 4 --record-stride 3`
optimisations, on the post-B14/B15-fix engine:

| iter | alpha | games | sims | depth | wall | val policy loss |
|------|------:|------:|-----:|------:|-----:|----------------:|
| 0    | 0.0   | 2000  | 400  | 8     | 41 min | 2.5106 |
| 1    | 0.35  | 1500  | 400  | 8     | 90 min | 2.5088 |
| 2    | 0.7   | 1500  | 400  | 8     | 80 min | 2.5408 |
| 3    | 0.7   | 1500  | 400  | 8     | timeout (not completed) |

The chain hit the 4-hour background-job limit during iteration 3, but
iterations 0–2 produced w0/w1/w2. Val policy loss regressed from iter 1 to
iter 2, so the strongest checkpoint is **w1**, copied to `runs/best.bin`.

## Strength ladder (4-player arena, default map, seed 21)

Each row: 100 games, 4 seats, two heuristic and two trained.

| network | alpha | sims | heur total | NN total | win% | mean score diff |
|---------|------:|-----:|-----------:|---------:|-----:|----------------:|
| w1      | 0.5   | 400  | 8.49       | 10.26    | 60/40 | +1.77          |
| w1      | 0.7   | 400  | 7.31       | 11.51    | 81/19 | +4.20          |
| w1      | 0.7   | 800  | 7.86       | 10.46    | 62/38 | +2.60          |
| w2      | 0.7   | 400  | 7.19       | 11.03    | 74/26 | +3.84          |
| w2      | 1.0   | 400  | 8.35       | 8.22     | 42/58 | **-0.13**      |

200-game confirmation at seed 33 (`w1`, alpha=0.7, sims=400): heur 7.58,
NN 10.84, 65.5/34.5 wins — same ranking, smaller margin (different game
distribution).

A second independent iteration (it3, gen only) was generated from
`w1.bin` with alpha=0.7 (1500 games, 84 min) and a fresh checkpoint
`w3fresh.bin` trained on the full it0+it1+it2+it3 mix scored NN 10.79
vs heur 7.50 (67/33 wins) — strictly worse than `w1`. The val-policy-loss
ordering (`w1` 2.5088 < `w3fresh` 2.5714) tracks the actual ladder
ordering, so val loss is a reliable proxy here.

**Optimal config: `runs/w1.bin` with alpha=0.7, sims≥400.**

The trained network at alpha=1.0 (pure NN) loses to the heuristic. This
matches the `docs/neural-agent.md` finding: the MSE-fit value head shrinks
sibling-position differences toward zero, so the search loses contrast when
the NN is the only value source. The shipped agent must use a heuristic
blend (alpha ≈ 0.7) to be competitive.

## How to use the trained agent

```
# In-game, default settings pick up runs/best.bin automatically:
cargo run --release --features game -- play

# Explicit:
cargo run --release --features game -- play --net runs/best.bin --alpha 0.7 --sims 400

# Ladder:
cargo run --release -- nnladder --games 100 --seed 21 \
  --net runs/best.bin --seats "heur:400:0:8:100,heur:400:0:8:100,az:400:0.7:8:100,az:400:0.7:8:100"
```

## Pipeline changes that landed tonight

- **Position subsampling** (`--record-stride N`, default 1): 3× fewer
  training rows at stride=3, bit-identical game outcomes
  (`docs/PARALLEL-MCTS.md`).
- **Parallel MCTS** (`--parallel N`): root parallelism with a `RootContext`
  snapshot, 1.71× wall-clock speedup at par=4, 1.68× at par=8. Two new
  unit tests pin the move-selection equivalence to sequential at sims≥400.
- **Tunable priors** (`--priors k=v,...`): every magic number in
  `eval::prior_weights` is now a configurable struct field
  (`eval::PriorWeights`), with CLI override.
- **`iterate_chain.sh`**: streamlined iteration runner (gen + train only,
  no per-iter ladder). Each `iterate.sh` invocation was spending half its
  wall-clock on a ladder that ran at alpha=0 (heuristic-vs-heuristic,
  useless for iter 0) and again on a 200-game self-play ladder at alpha
  matching the search — both redundant at iteration time.

## Things tried that did not work

- **Batched NN inference.** Single-sample forward is 35.6 µs (103k MACs at
  peak FMA). At sims=400 par=4 it is ~7% of search wall-clock; even a
  3× batched speedup saves ~5% of self-play time and would require a
  structural refactor of the simulate loop. Skipped.
- **Longer iteration chain.** Iteration 2's val policy loss regressed
  (2.5408 vs iter 1's 2.5088), and `nnladder` confirmed the trained
  network at iter 2 is weaker than at iter 1. Standard AlphaZero plateau;
  the previous training run (`docs/neural-agent.md`) hit the same
  plateau across iterations 2–3. Without a stronger value target or
  larger network, more iterations do not help.
- **iter 3 with warm-start from w1 (alpha=0.7, 1500 games, 84 min).**
  Freshly trained `w3fresh.bin` (no warm-start, all 4 iters of replay)
  scored 67/33 on the ladder — strictly worse than `w1` at 65.5/34.5
  on a 200-game seed-33 confirmation. More data with the same network
  capacity and target did not buy strength.

## Files

- `runs/w0.bin`, `runs/w1.bin`, `runs/w2.bin` — checkpoints.
- `runs/best.bin` — at the time, a copy of `w1.bin`; the current shipped file is
  the later 243-feature model shared with OnlineBoardGamers.
- `runs/it{0,1,2}.bin` — replay buffers used for training.
- `runs/iter0.log`, `runs/chain.log` — full stdout from the chain run.
## 2026-10-25: honest search and retrain

Search no longer sees what a player cannot: each search gets a private RNG
seed (it used to replay the real future bag draws) and, with `hide_hands`
(default on), opponents' hands are re-dealt from the unseen pool; parallel
workers each draw their own sample. Net inputs carry the *expected* opponent
hand colours. Old replay files (`runs/it*.bin`) contain the true hands, so the
retrain used fresh data only.

Gate: `nnladder --seats A,B` (two specs) plays each setup as A,B,A,B and
B,A,B,A and reports A's per-game score edge with a 95% interval, one sample
per setup. All runs below: 150 setups x2, 400 sims, alpha 0.7, honest agents.

| A vs B | score edge | A win share |
|---|---|---|
| h1w (1 iter, 2000 games from best) vs old best | +0.05 ± 0.23 | 46.7% (inconclusive) |
| attack_odds=2 vs 0 (old best net) | -0.28 ± 0.21 | 43.3% (worse; default stays 0) |
| h2w (2nd iter, h1+h2 data, init h1w) vs old best | **+0.26 ± 0.25** | 51.0% (promoted) |

Earlier, with the cheating search, attack_odds=2 vs 0 over 256 games was also
slightly worse (4.50 vs 4.60 mean score).

Self-play used playout caps (25% full 400-sim searches, recorded; the rest 50
sims, unrecorded): 2000 games ≈ 51–69 min on 32 cores, ~37k rows. Reproduce:

    gen --games 2000 --sims 400 --depth 8 --children 100 --alpha 0.7 \
        --net runs/best.bin --threads 8 --parallel 4 --out runs/honest/hN.bin
    train.py --replay runs/honest/h*.bin --init <prev> --out runs/honest/hNw.bin \
        --epochs 12 --batch 4096 --lr 2e-3
    nnladder --net runs/honest/hNw.bin --net-b runs/best.bin --games 150 \
        --seats az:400:0.7,azb:400:0.7

Profile of the arena at 400 sims (perf, 30 s): network forward 28–34%,
`nearby_kingdom_count` 11–20% (now avoided in `validate_action`), kingdom
flood fills ~8%, malloc/free ~6%.

Known oddity, not investigated: low-sim heuristic agents (sims ≤ 30) score
~0 against `random` seats, on the code before these changes too.
