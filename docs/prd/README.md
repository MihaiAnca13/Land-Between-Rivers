# Tigris & Euphrates — PRD File System

This directory is the product requirements backbone for turning the current
2-player engine into a fully fledged 2/3/4-player game with a strong,
multiplayer-aware search agent and a procedural-map evaluation pipeline.

Each document is normative (MUST / SHOULD / MAY) and maps 1:1 to a workstream in
`docs/dev/PLAN.md`. The rulebook source of truth is
`Tigris_&_Euphrates.txt` (Eric Postpischil condensed rules, incorporating the FAQ).

| ID  | Document | Scope |
|-----|----------|-------|
| 000 | [overview.md](000-overview.md) | Goals, non-goals, glossary, acceptance criteria |
| 001 | [game-rules.md](001-game-rules.md) | Complete action/turn/scoring rules (all player counts) |
| 002 | [multiplayer.md](002-multiplayer.md) | 2/3/4-player adaptation, turn order, conflicts |
| 003 | [ai-search.md](003-ai-search.md) | Baseline heuristic PUCT (v0) |
| —  | [../PRD-AI-STRENGTH.md](../PRD-AI-STRENGTH.md) | **Active**: agent-strength roadmap + ladder |
| 004 | [map-evaluation.md](004-map-evaluation.md) | Procedural maps + self-play evaluation (**deferred**) |

## Status legend

- `SPEC` — fully specified here, implementation tracked in `docs/dev/PLAN.md`.
- `PARTIAL` — some code exists, gaps enumerated.
- `DONE` — implemented and covered by tests (see `docs/dev/PLAN.md` checkboxes).

## Invariants

1. All 2-player behaviour verified by the existing test suite MUST keep passing.
2. Every rule change MUST ship with an executable test in the engine's
   `#[cfg(test)]` module or `tests/`.
3. The search agent MUST be deterministic given a fixed seed and a fixed
   simulation budget (see [003](003-ai-search.md)).
