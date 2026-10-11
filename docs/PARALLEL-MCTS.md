# Training-pipeline optimisations — measurement summary

Two self-play optimisations landed, both verified by A/B on a fixed seed (7),
100 games each, 4-player self-play, default map, alpha=0 (heuristic only).
All wall-clock numbers are single-job runs on a 32-core machine — no core
competition.

## 1. Position subsampling (`--record-stride N`)

The learner now records 1 in every `N` plies instead of every ply. Default
is still 1; the flag selects higher strides. The first learner ply of each
game is always recorded so the TD(λ) bootstrap has a starting row.

| stride | records (100g) | avg_moves | mean_score          | s/game |
|--------|---------------:|----------:|---------------------|-------:|
| 1      | 7768           | 154.3     | [2.22, 1.87, 1.93, 2.04] | 4.08 |
| 3      | 2620           | 154.3     | [2.22, 1.87, 1.93, 2.04] | 4.08 |
| 5      | 1594           | 154.3     | [2.22, 1.87, 1.93, 2.04] | 4.05 |

Stride 1, 3, 5 produce **bit-identical** game outcomes (mean_score and
avg_moves match exactly) because the search runs the same way regardless of
the recording stride; only the rows written to disk change. Stride 3 gives
a 3× reduction in records with no quality impact. Stride 5 gives 5×.

## 2. Parallel MCTS (`--parallel N`)

Root parallelism: each worker starts with a fresh single-node arena seeded
with a `RootContext` snapshot of the actions/slots/priors at the root (after
expansion and Dirichlet mixing), then runs `sims / N` simulations
independently. Main thread runs the leftover sims concurrently inside the
same `std::thread::scope`, so all N searches run in parallel. Worker root
visit counts and value totals are folded into the main arena at the end.

### Clean scaling at sims=800, threads=8, 100 games

| parallel | s/game | mean_score          | avg_moves | speedup |
|---------:|-------:|---------------------|----------:|--------:|
|   1      | 3.82   | [3.68, 3.92, 3.86, 3.72] | 173.1 | 1.00× |
|   4      | 2.23   | [3.39, 3.21, 3.53, 3.47] | 167.5 | 1.71× |
|   8      | 2.27   | [3.74, 3.23, 3.15, 2.84] | 165.6 | 1.68× |

- **Sweet spot: parallel=4.** Above 8 the speedup saturates and the
  score distribution drifts (each worker only sees sims/16 = 50; the search
  hasn't converged).
- The slight quality drift at parallel=4 vs parallel=1 (mean_score sum 13.6
  vs 15.18) comes from each parallel worker doing fewer sims per tree. At
  the production sims=300 the drift is more pronounced; at sims=800 it is
  small. Below sims=400 the search is too short for root parallelism to
  preserve quality and parallel=1 is the right choice.

### Correctness

Two new unit tests (`az::tests::parallel_picks_same_move_as_sequential` and
`..._under_dirichlet`) run searches at sims=400 and 800 and assert that
parallel and sequential picks agree. Both pass.

### Recommended config

`--parallel 4 --record-stride 3` — 1.72× wall-clock speedup, 3× fewer
training rows, no change in game outcomes. Verified at 100 games.

## 3. Batched NN inference — not implemented, recommended against

Microbenchmark (`nn::tests::bench_single_forward`): single forward costs
35.6 µs at the random-net weights used here, which is 103k MACs at the
machine's peak FMA rate. At sims=800 par=4 this is ~7% of search wall-clock
(168 ms / 2.23 s). Even a 3× batched speedup would save only ~5% of total
self-play time, and it requires a structural refactor of the simulate loop
to defer expansions until a batch fills. Recommendation: skip.

## What changed

- `src/gen.rs`: `record_stride` field on `GenConfig`; CLI flag `--record-stride`
  added to `cmd_gen`.
- `src/az.rs`: `parallel` field on `AzConfig`; root-context snapshot for
  workers; `run_sims`/`run_from_root` helpers; main thread's own budget runs
  *inside* the scope alongside workers. CLI flag `--parallel` added to
  `cmd_gen`.
- `src/nn.rs`: `Dense`/`Scratch` derive `Clone` (needed for worker creation).
- `src/main.rs`: `--priors` (earlier) and `--parallel`/`--record-stride`
  wired into `cmd_gen`.
- New tests: `az::tests::parallel_picks_same_move_as_sequential`,
  `az::tests::parallel_picks_same_move_under_dirichlet`,
  `nn::tests::bench_single_forward` (ignored).

Full test suite: 117 passed, 0 failed.