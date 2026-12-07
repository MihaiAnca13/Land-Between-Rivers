# Neural agent — architecture, results, and what to do next

The heuristic PUCT in `puct.rs` saturates against its own leaf evaluation:
fifteen times the simulations buys about +24% score and then flattens, rollouts
add nothing because there is nothing better to sample, and the leaf coefficients
cannot be tuned because the objective is too noisy. This workstream attacks
that constraint directly — the search is only ever as good as the value it
backpropagates.

**Status: the search and training pipeline work end to end and are correct. The
shipped `runs/best.bin` is the current 243-feature model shared with
OnlineBoardGamers. The measurements below come from earlier 193-feature runs and
are kept as history; they are not a benchmark of the current checkpoint.**

## Current checkpoint (measured 2026-12-06)

The shipped `runs/best.bin` (243 features) against the hand-written evaluator on
the default map, seed 21, 400 simulations, depth 8, 100 children, α = 0.7. The
gate plays 300 paired setups in both seat orientations, 600 games total:

| metric | value |
|---|---:|
| mean score edge (candidate minus heuristic, per seat) | **+1.667** |
| 95% CI | **±0.188** |
| share of top finishes | **74.0%** |
| games | 600 |

The candidate is better with the confidence interval well clear of zero.

```sh
cargo run --release -- nnladder --games 300 --seed 21 --net runs/best.bin \
  --seats "az:400:0.7:8:100,heur:400:0:8:100"
```

## What it is

MCTS-maxⁿ guided by a small policy/value network, trained on its own play.

```
features.rs        243 scalars per position, from the mover's point of view
nn.rs              3-layer MLP, hand-rolled mat-vec, binary weight file
az.rs              MCTS-maxⁿ: NN priors, NN values, subtree retained between plies
replay.rs          flat float replay file (features, slot indices, visit target, values)
gen.rs             32-core self-play, one replay shard per worker
train/train.py     PyTorch trainer, GPU, writes the weight file Rust reads
train/iterate.sh   one full iteration: self-play → train → 4p ladder
```

### Design decisions that are not the default

**maxⁿ backup, not negation.** Alpha-beta negates on every seat change, which
asserts the game is zero-sum. In 3–4 players every seat maximises its own
score, so a node backs up only its own seat's component of a per-seat value
vector.

**The tree survives between plies.** A fresh tree per move throws away every
simulation spent on the part of the position that has not changed. The retained
subtree is reused when `TnEGame::identity_hash` — which covers *every* field
that can affect future play, unlike the leaner search hash — matches, which
happens on the second action of a seat's own turn. `tree_reuse_agrees_with_a_fresh_search`
pins this: reuse must not change the chosen move.

**Factorised policy head.** The move set is several hundred strong at a
mid-game node; the full product of kind × position × colour would need ~10⁴
outputs, so a move scores as the sum of five small terms, and the
position × colour term carries the interaction that matters. The fifth term,
`score`, says whether the action banks a cube immediately and in which colour:

```
logit(a) = kind[k] + poscolour[pos][c] + kindcolour[k][c] + mag[m] + score[s]
```

**Graded value targets.** A 4p win flag is a quarter of the signal and nearly
constant until the endgame. The value head is trained against
`0.5 + 0.5·tanh((final_score − field_mean) / 4)`, the quantity the game scores
on. A win head is trained alongside it and can be selected with
`value_source = Win`.

**One network call per node.** Priors and value come from the same forward pass;
doing them separately doubles the search cost for the same answer because the
trunk is most of the network.

**Alpha ramp.** Iteration 0 searches with the hand-written evaluator alone. That
is the only thing stronger than nothing available at the start, so the first
checkpoint is at least as good as its bootstrap. Later iterations mix the
network in at 0.35, then 0.7, then 1.0.

## Results — 193-feature long run (2026-10-11)

> **The numbers below are historical.** They use the 193-feature encoder and
> predate the war fix (B14) and the TD(λ)/league changes, so they describe a
> different game, feature set and trainer. They are not comparable with the
> current 243-feature checkpoint. Kept only to show what the earlier pipeline
> measured.

Schedule: 3000 games per iteration, 200 simulations, depth 8, 100 children, the
learner in 2 of the 4 seats, λ = 1.0 for the net-less bootstrap and 0.9 after,
pool = self + evaluator + the three most recent checkpoints. ~6 h, 4 iterations,
12 000 games. Ladder: candidate (the trained network at α = 1, 400 sims) in
seats 0 and 2 against the hand-written evaluator (α = 0, 400 sims) in seats 1
and 3, 200 games, seed 21, identical boards.

| iter | α (data) | candidate | evaluator | cand rank | eval rank | gate |
|---|---|---|---|---|---|---|
| 0 | – (no net) | 3.65 | 4.40 | 1.69 | 1.31 | promoted |
| 1 | 0.55 | **4.79** | 4.14 | **1.36** | 1.65 | promoted |
| 2 | 0.70 | 4.79 | 4.52 | 1.44 | 1.58 | stale |
| 3 | 0.55 | 4.81 | 4.39 | 1.36 | 1.64 | stale |

**The network overtook the hand-written evaluator at iteration 1** (~6 000
games) and stayed ahead: roughly **+0.4 mean score per seat and 0.25 rank
positions**, consistent across both seat pairs in all three iterations. That is
the crossover this workstream existed for.

**It then plateaued.** Candidate mean 4.79 / 4.79 / 4.81 across iterations 1–3:
9 000 further games bought nothing measurable. All the movement was iteration
0 → 1. The plateau gate had counted two stale iterations when the wall-clock
budget ended the run.

Three things worth reading into it:

- **α walked itself back down** (0.70 → 0.55 → 0.40) because raising it did not
  move the gate. In that run the network was best used as a *partial* blend with
  the hand-written evaluator when generating data, even though at play time the
  pure network (α = 1) was the strongest agent measured.
- **The iteration 0 → 1 jump is confounded.** It changed data volume, λ (1.0 →
  0.9) and the league in one step. Attributing it to TD(λ) specifically would
  need an ablation that was not run.
- **The rank edge is the steadier signal than the score edge.** At n = 200 the
  mean score carries roughly ±0.35 (its per-cell std is ~2.5), while the mean
  rank is ±0.1. The score gap wobbles between iterations; the ~0.25 rank gap
  does not.

Training losses across the run: policy 2.60 → 2.71 (rising as the data got more
diverse, which is expected), value MSE 0.027 → 0.019, win BCE 0.50 → 0.48.

**Conclusion: the loop works and beats the bootstrap, but saturates at this
scale.** The plateau says the next lever is volume or capacity — a bigger
network, more simulations per move, or features the current 243 do not carry —
not more iterations of the same size. That run promoted `runs/w1.bin`; the
current shipped `runs/best.bin` is a later 243-feature model, not those weights.

## Results (measured 2026-10-10)

### The search beat the incumbent

4p, default map, seed 21, 240 games, paired seats (candidate in 0 and 2, legacy
PUCT in 1 and 3), so both play the same boards.

| agent | mean score | top finishes | mean rank |
|---|---|---|---|
| `az` heuristic value, 400 sims, depth 8 | **4.62 / 4.62** | 26.7% / 28.7% | 1.47 / 1.42 |
| legacy `puct` 400 sims, depth 6 | 4.42 / 4.41 | 22.1% / 22.5% | 1.57 / 1.54 |

`az` wins all three metrics in both seat pairs. This is still a ±6-point 95%
interval at n=240, so it is a modest but consistent win, not a rout.

### Before/after: the agent that shipped

The previously shipped play opponent was legacy `puct` at 800 simulations. The
shipped opponent is now `az` at 1600, against it, paired seats, 240 games:

| agent | mean score | top finishes | mean rank |
|---|---|---|---|
| `az`, 1600 sims (now shipped) | **4.90 / 5.02** | 29.2% / 28.3% | 1.37 / 1.39 |
| legacy `puct`, 800 sims (previously shipped) | 4.47 / 4.36 | 23.8% / 18.8% | 1.62 / 1.62 |

+12% mean score, top-finish rate up by a third in relative terms, and a quarter
of a rank position, consistent across both seat pairs.

### Compute now scales — the retained tree and a real horizon changed this

Same setup, incumbent's 400-sim budget against 1600 sims of the same agent:

| agent | mean score | top finishes | mean rank |
|---|---|---|---|
| `az` heuristic value, **1600 sims** | **4.95 / 5.13** | 28.3% / 30.0% | 1.40 / 1.38 |
| `az` heuristic value, 400 sims | 4.40 / 4.58 | 20.8% / 20.8% | 1.63 / 1.60 |

Four times the simulations is worth **+0.55 mean score and about half a rank
position**. The old `PRD-AI-STRENGTH` figure was +24% for 15×, and the reason it
was that flat is now visible: the legacy search rebuilt its tree every move and
walked a fresh path to a depth-6 horizon every simulation (2.7 expansions per
simulation against ~1 for a warm tree), so most of the compute went on
re-deriving what it already knew. Retaining the subtree between plies and
descending each simulation to a turn boundary at depth 8 is what turned compute
back into strength. It also means the play budget is a real strength knob rather
than a diminishing-returns dial.

### Earlier 193-feature run: the network was not yet usable in the search

4000 self-play games (679 225 positions), 25 epochs, 194 k parameters, ~14 s of
GPU time. Held-out (split by game, not by record):

| head | correlation with the realised target |
|---|---|
| value (utility vector), per seat | 0.71 – 0.73 |
| value, the mover's own seat | 0.715 |
| win | 0.53 – 0.55 |
| own final score | 0.661 |

It learns the outcomes. It is still a **worse estimator than the hand-written
evaluator**, whose correlation with final margin was ~0.9 (measured before the
rules-bug campaign; the direction is what matters here). A search is only as
good as its leaf value, and every way of putting the network in makes the agent
worse. All rows below are the same 240 games, seed 21, candidate in seats 0 and
2 against the heuristic in seats 1 and 3:

| search value | candidate mean | heuristic mean | verdict |
|---|---|---|---|
| network utility, α = 1 | 3.24 | 3.85 | loses |
| network win head, α = 1 | 3.24 | 3.85 | loses |
| network value, α = 0.25 | 3.69 | 3.93 | loses |
| network priors only, heuristic value | 3.42 | 4.24 | loses |
| network, α = 1, **1600** sims | 4.19 | 4.05 | draws, at ~2.5× the per-sim cost |
| heuristic, **1600** sims | 5.04 | 4.49 | **wins** |

The last two rows are the decisive ones: the network carrying four times the
simulations only draws with the heuristic at one quarter of them, while the
heuristic carrying four times the simulations wins outright. More search does
not rescue the network at this data volume.

Two extra observations from the trained checkpoint:

- The value predictions are **attenuated**: prediction std 0.154 against target
  std 0.217 (ratio 0.71). An MSE fit shrinks differences toward the mean, and a
  search compares siblings, so it sees a smaller signal than the target carries.
  `value_gain` in `AzConfig` was added to test sharpening; it did not close the
  gap.
- The policy head is close to a function of action *kind and colour* only — six
  different black-leader placements score within 0.07 logits of one another —
  and it prefers leaders early, which is correct T&E strategy, but the missing
  positional resolution is consistent with too little data.

### Conclusion

The pipeline is correct and the data it produces is unbiased (the value target
is the true game outcome). That 4000-game checkpoint was simply early: 4000 games
is a rounding error next to what this game needs. The current game defaults to
the shipped checkpoint at α = 0.7 when `runs/best.bin` exists; pass `--alpha 0`
to play with the hand-written evaluator alone.

## Credit assignment: TD(λ) and the search value

The first pipeline trained on a single Monte-Carlo signal: every position in a
game was labelled with the terminal outcome. For a 170-ply game that is one
noisy number, delivered at the end, spread over 170 states — which is why 4 000
games was nowhere near enough.

Two changes, both now in:

**The search value is recorded.** Every simulation backs up its leaf value
through the root, so the visit-weighted mean at the root is a far lower-variance
estimate of the position than any single leaf evaluation. It is stored per record
(`replay.rs` → `SEARCH_VALUE`) and is what `MuZero`-style trainers bootstrap on.

**TD(λ) target.** With no intermediate reward in T&E the λ-return collapses to a
one-line backward recursion:

```text
y_last = z                                  # the true terminal utility
y_t    = (1-λ)·search_value[t+1] + λ·y_{t+1}
```

λ = 1 is exactly the old Monte-Carlo behaviour (kept as the control); λ < 1
propagates the outcome backwards immediately instead of waiting for the end of
the game. Default λ = 0.9.

**One caveat that matters:** at α = 0 the "search value" *is* the hand-written
evaluator, so bootstrapping on it trains the network to imitate the very thing it
is meant to overtake. `train/loop.sh` therefore forces λ = 1 while the search is
not network-backed, and only lets the bootstrap term in once it is.

## Opponent diversity: a league, not pure self-play

Pure self-play has two failure modes that bite hard in a 4-player game with
kingmaking:

- **Non-transitivity.** Strategies can cycle A > B > C > A with average strength
  flat.
- **Coverage collapse.** The state distribution is only what the current policy
  reaches, so the value function is worst exactly where play has stopped going.

`gen --pool` fills the non-learner seats by weighted sampling from a league:
`self` (the learner's own net), `heur` (the hand-written evaluator agent), or a
path to a past checkpoint. Any entry may carry `=alpha`. The default is
`self,heur`; `loop.sh` adds the three most recent checkpoints. The learner always
takes `--learner-seats` seats (default 2), and **only the learner's plies are
recorded** — a game against the evaluator is valuable for the positions it
creates, but imitating that agent's search directly would be off-policy imitation
of a different search. The value target is the outcome, which is unbiased
regardless of who moved.

## Long runs: train/loop.sh

```sh
HOURS=5.5 ALPHA0=0.4 bash train/loop.sh 0 40 3000 200 8
```

Each iteration: generate with the league at the current α → train with TD(λ)
warm-started from the incumbent → measure on a **fixed** ladder (the candidate at
α = 1 in seats 0 and 2, the hand-written evaluator at 400 sims in seats 1 and 3,
200 games), then log a row to `runs/progress.csv`.

- **The ladder is the only gate.** Losses, self-play scores and the search value
  all move for reasons unrelated to strength.
- **α adapts**: up by `ALPHA_STEP` while the ladder improves, down on a
  regression. Generating at α = 1 with a network weaker than the evaluator feeds
  the trainer worse games than the bootstrap did.
- **Plateau stop**: `PLATEAU_PATIENCE` iterations without a gain above
  `MIN_GAIN` ends the run and says so.
- **Time budget**: `HOURS` stops it between iterations.

## Running it

```sh
# one iteration: self-play -> train -> ladder
./train/iterate.sh 0 3000 300 8      # alpha 0, from the hand-written evaluator
./train/iterate.sh 1 3000 300 8      # alpha 0.35, warm-started

# the pieces on their own
cargo run --release -- gen --games 3000 --sims 300 --depth 8 \
    --alpha 1.0 --net runs/best.bin --out runs/data.bin
.venv/bin/python train/train.py \
    --replay runs/data.bin --out runs/w.bin --init runs/best.bin --epochs 12

# strength: candidate in seats 0,2, incumbent in 1,3, same games
cargo run --release -- nnladder --games 400 --seed 21 --net runs/best.bin \
    --seats "az:400:1:8:100,heur:400:0:8:100,az:400:1:8:100,heur:400:0:8:100"

# where the search's time goes
cargo run --release -- nnbench --net runs/best.bin --sims 400 --depth 8

# play it
cargo run --release --features game -- play --players 4 --seat 1 --sims 4000
```

Seat specs are `az|heur|azb:<sims>:<alpha_policy>:<depth>:<children>[:<descend>[:<alpha_value>[:<source>[:<gain>]]]]`,
`puct:<sims>:<depth>:<children>`, or `random`. `az` uses `--net`, `azb` uses
`--net-b`, `heur` ignores both.

## What to do next

1. **More games.** This is the whole answer. At 0.56 s/game on 32 cores, 40 000
   games is about six hours and 11 GB of replay. Run
   `./train/iterate.sh` repeatedly; promote only on the 4p ladder.
2. **Re-measure the crossover honestly.** The moment the network's correlation
   with the mover's realised margin passes ~0.9 the incumbent wins vanish. Track
   it with the diagnostic in this document's method (split by game).
3. **Then start ramping α** and stop generating with α = 0.
4. Only after that is it worth tuning architectures — and only against the
   ladder, never against loss.

## Bugs the pipeline caught while being built

Each was found by a test rather than in a game, and each is now covered:

- `Net::forward` handed the policy logits back by `mem::take`-ing them out of
  the scratch buffer, so the *second* inference in any process wrote into a
  zero-length vector and panicked.
- The simulation loop broke as soon as it reached a node with a cached value, so
  the tree froze after the first descent and every later simulation re-evaluated
  a shallow node. It looked like a working search and scored 1.7 points below
  the legacy agent.
- `c_puct_base` (since removed) defaulted to 25 000. The term was `cb·√P·N/(n+1)` and `N` is
  *cumulative* visits, so with a retained tree it swamped the first-order term
  and the search went breadth-first: ~48 expansions per simulation, 242 µs/sim.
  At 0 it picks the same opening as the legacy agent, with 103 of 200 visits on
  it.
- The replay writer never filled `GAME_INDEX`, so every record claimed to be
  from game 0; the trainer's holdout then split *within* games and the first run
  fitted 513 k records of nothing. The trainer now refuses to start.
- The feature vector's inactive-seat padding was one element wider than the live
  branch, so the vector length depended on which seat was to move.
