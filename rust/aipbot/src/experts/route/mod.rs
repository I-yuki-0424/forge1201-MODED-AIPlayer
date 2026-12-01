//! src/experts/route (docs/implemented/ROUTE-v1.md): chunk-exit routing. The decision (candidates.js, features.js, policy.js) is aipcore::route,
//! the exact port the JS runs on bot worlds (src/core/route.js); `policy` loads models/experts/route.json (or the heuristic vector),
//! `router` is the walk (router.js), `stats` its counters.

pub mod policy;
pub mod router;
pub mod stats;
