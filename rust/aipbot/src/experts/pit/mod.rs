//! src/experts/pit (docs/implemented/PIT-EXPERT-v1.md): the open-pit station planner. `model` is the cell model of one chunk and the
//! features of every station (rl3/pitsim.py), `policy` the scoring network (models/experts/pit.json, loaded at run time).

pub mod model;
pub mod policy;
