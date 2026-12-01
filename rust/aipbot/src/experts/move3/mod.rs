//! src/experts/move3 (RL-MOVE-v3, docs/implemented/MOVE-v3.md): the learned cell-level walk. `spec` is the contract with the trainer,
//! `rules` the simulator's actions, `obs` the observation, `policy` the network (models/experts/move3.json, loaded at run time), `view` the
//! world as the policy knows it, `walk` the loop on the action layer, `stats` its counters.

pub mod obs;
pub mod policy;
pub mod rules;
pub mod spec;
pub mod stats;
pub mod view;
pub mod walk;
