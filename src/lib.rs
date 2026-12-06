//! `kn` — local-first OKF v0.3 knowledge-vault engine.
//!
//! Deterministic spine only: scaffold, ingest, lint, query, graph export. The
//! judgement-heavy steps (raw → wiki compilation, fact correction, session distillation)
//! are specified as contracts in `spec/` and executed by an agent.

pub mod graph;
pub mod hash;
pub mod ingest;
pub mod json;
pub mod lint;
pub mod mcp;
pub mod query;
pub mod scaffold;
pub mod skill;
pub mod spec;
pub mod vault;
pub mod yaml;
