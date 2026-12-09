//! The redstone components beyond wire, torches, diodes, observers, pistons, levers, buttons, hoppers, droppers and lamps (redstone.rs), as
//! vanilla 1.21.1 runs them (FABRIC-ENGINE-v1 section 7, unit 6). A child of redstone.rs: it uses that file's Level.setBlock, neighbour
//! updater, scheduled ticks, block events and signal getters, and redstone.rs calls in here from each BlockBehaviour hook (neighborChanged,
//! updateShape, onPlace, onRemove, tick, getSignal / getDirectSignal, getStateForPlacement / setPlacedBy, useWithoutItem,
//! getAnalogOutputSignal) for the blocks it does not handle itself.
//!
//! Now as vanilla: doors (both halves, the same-door-type source ignored), trapdoors, fence gates (in_wall too); rails (RailState placement
//! and connection, BaseRailBlock survival and its updates, RailBlock's corner update from a signal source, PoweredRailBlock's 8-rail
//! propagation for powered and activator rails); pressure plates (EVERYTHING / MOBS, weighted 15 / 150, 20 / 10 ticks) and tripwire with its
//! hooks (TripWireHookBlock.calculateState up to 41 strings) for the players and item entities serve has; target (power, its tick, the hit
//! as a hook); daylight detectors (gameTime % 20, skyDarken, the sun angle with Mth's sine table); note blocks (instrument from the blocks
//! above and below, the block event); bells (POWERED, the ring's block event); lightning rods (the strike as a hook); copper bulbs;
//! crafters (TRIGGERED, the tick 4; crafting itself is a hook: serve has no crafter Items); lecterns (the page pulse as a hook); trapped
//! chests (the openers of ContainerOpenersCounter, with chests' and barrels' recheck ticks and block events); comparator readings of the
//! state-based analog blocks.
//!
//! Approximated: the daylight detector's sky light is the straight column above it (15, minus max(1, lightBlock) for each block that does not
//! let the sky through), not the light engine's sideways spread; rain and thunder are not modelled (skyDarken as in clear weather). The
//! openers' recheck counts every player with the menu open (vanilla: those within reach + 4 of the block; the menu closes beyond reach + 4).
//! Hooks without the entities behind them: detector rails (no minecarts: never pressed), target hits, lightning, lectern pages, jukebox
//! records, chiseled bookshelf slots, item frames.
use super::*;
use std::sync::OnceLock;

// ---- names ----
fn door(n: &str) -> bool { n.ends_with("_door") }
fn trapdoor(n: &str) -> bool { n.ends_with("_trapdoor") }
fn gate(n: &str) -> bool { n.ends_with("_fence_gate") }
fn plate(n: &str) -> bool { n.ends_with("_pressure_plate") }
fn weighted(n: &str) -> bool { n.ends_with("weighted_pressure_plate") }
fn bulb(n: &str) -> bool { n.ends_with("copper_bulb") }
/// BaseRailBlock.isRail (BlockTags.RAILS).
fn rail(n: &str) -> bool { matches!(n, "rail" | "powered_rail" | "detector_rail" | "activator_rail") }
/// BaseRailBlock.isStraight: all rails but the plain one.
fn straight(n: &str) -> bool { n != "rail" }
/// BlockTags.WALLS.
fn wall(n: &str) -> bool { n.ends_with("_wall") }

// ---- signals ----
/// BlockBehaviour.getSignal of the components here.
pub(super) fn signal(s: &Sim, q: P, st: u16, _dir: usize) -> i32 {
    let d = &s.d;
    let n = nm(d, st);
    let lit = |k: &str| if on(d, st, k) { 15 } else { 0 };
    match n {
        _ if plate(n) => plate_signal(d, st),
        "detector_rail" | "tripwire_hook" | "lectern" | "lightning_rod" => lit("powered"),
        "target" | "daylight_detector" | "sculk_sensor" => power(d, st),
        "calibrated_sculk_sensor" => if _dir != facing(d, st) { power(d, st) } else { 0 },   // CalibratedSculkSensorBlock.getSignal
        "trapped_chest" => s.rs.openers.get(&q).copied().unwrap_or(0).clamp(0, 15),   // TrappedChestBlock: ChestBlockEntity.getOpenCount
        "jukebox" => s.rs.playing.get(&q).copied().unwrap_or(0),                       // JukeboxBlock.getSignal: 15 while a song plays (unit DT9)
        _ => 0,
    }
}
/// BlockBehaviour.getDirectSignal of the components here.
pub(super) fn direct(s: &Sim, q: P, st: u16, dir: usize) -> i32 {
    let d = &s.d;
    let n = nm(d, st);
    match n {
        _ if plate(n) => if dir == UP { plate_signal(d, st) } else { 0 },
        "detector_rail" | "lectern" | "trapped_chest" | "sculk_sensor" | "calibrated_sculk_sensor" => if dir == UP { signal(s, q, st, dir) } else { 0 },
        "tripwire_hook" | "lightning_rod" => if on(d, st, "powered") && facing(d, st) == dir { 15 } else { 0 },
        _ => 0,
    }
}
/// BlockBehaviour.getAnalogOutputSignal of the blocks whose reading is their state (or a block entity serve does not keep: 0); None for the
/// containers, which the server reads (Rs.container_signal).
pub(super) fn analog_of(d: &Data, st: u16) -> Option<i32> {
    let n = nm(d, st);
    let int = |k: &str| pr(d, st, k).parse::<i32>().unwrap_or(0);
    Some(match n {
        "composter" | "water_cauldron" | "powder_snow_cauldron" => int("level"),   // ComposterBlock, LayeredCauldronBlock
        "lava_cauldron" => 3,
        "cauldron" => 0,                                                            // AbstractCauldronBlock: BlockBehaviour's 0
        "cake" => (7 - int("bites")) * 2,                                           // CakeBlock.getOutputSignal
        _ if n.ends_with("candle_cake") => 14,                                      // CandleCakeBlock: FULL_CAKE_SIGNAL
        "end_portal_frame" => if on(d, st, "eye") { 15 } else { 0 },
        "respawn_anchor" => (int("charges") as f32 / 4.0 * 15.0).floor() as i32,   // getScaledChargeLevel
        "beehive" | "bee_nest" => int("honey_level"),
        _ if bulb(n) => if on(d, st, "lit") { 15 } else { 0 },
        // block entities serve does not keep: no book, record, last slot, cart, vibration or command (each reads 0 then)
        "chiseled_bookshelf" | "detector_rail" | "sculk_sensor" | "calibrated_sculk_sensor" | "command_block"
        | "chain_command_block" | "repeating_command_block" | "crafter" => 0,
        _ => return None,
    })
}
fn plate_signal(d: &Data, st: u16) -> i32 { if weighted(nm(d, st)) { power(d, st) } else if on(d, st, "powered") { 15 } else { 0 } }

// ---- the hooks redstone.rs calls ----
/// BlockBehaviour.neighborChanged (`src`: the block type the update names).
pub(super) fn neighbor_changed(s: &mut Sim, p: P, st: u16, src: u16) {
    let d = s.d.clone();
    let n = nm(&d, st);
    match n {
        // DoorBlock.neighborChanged: the cell or the other half's cell powered; an update from this door type is ignored
        _ if door(n) => {
            let other = if pr(&d, st, "half") == "lower" { UP } else { DOWN };
            let pw = has_neighbor_signal(s, p) || has_neighbor_signal(s, off(p, other));
            if ty(&d, st) != src && pw != on(&d, st, "powered") { set_block(s, p, with(&d, with(&d, st, "powered", tf(pw)), "open", tf(pw)), 2, REC); }
        }
        // TrapDoorBlock.neighborChanged
        _ if trapdoor(n) => {
            let pw = has_neighbor_signal(s, p);
            if pw != on(&d, st, "powered") {
                let u = if on(&d, st, "open") != pw { with(&d, st, "open", tf(pw)) } else { st };
                set_block(s, p, with(&d, u, "powered", tf(pw)), 2, REC);
                water_tick(s, p, st);
            }
        }
        // FenceGateBlock.neighborChanged
        _ if gate(n) => { let pw = has_neighbor_signal(s, p); if pw != on(&d, st, "powered") { set_block(s, p, with(&d, with(&d, st, "powered", tf(pw)), "open", tf(pw)), 2, REC); } }
        _ if rail(n) => rail_neighbor_changed(s, p, st, src),
        // NoteBlock.neighborChanged: playNote on the rising edge, then POWERED with flags 3
        "note_block" => { let pw = has_neighbor_signal(s, p); if pw != on(&d, st, "powered") { if pw { play_note(s, p, st); } set_block(s, p, with(&d, st, "powered", tf(pw)), 3, REC); } }
        // BellBlock.neighborChanged: attemptToRing (BellBlockEntity.onHit: block event 1 with the facing), then POWERED with flags 3
        "bell" => { let pw = has_neighbor_signal(s, p); if pw != on(&d, st, "powered") { if pw { block_event(s, p, st, 1, facing(&d, st) as u8); s.rt.bells.push(p); } set_block(s, p, with(&d, st, "powered", tf(pw)), 3, REC); } }
        _ if bulb(n) => bulb_flip(s, p, st),
        // TntBlock.neighborChanged / onPlace (prime + removeBlock on a signal): HOOK for the explosions unit; until then TNT stays a block
        "tnt" => {}
        // CrafterBlock.neighborChanged: a tick in 4 on the rising edge; TRIGGERED (and CRAFTING off) follow with flags 2
        "crafter" => {
            let pw = has_neighbor_signal(s, p); let t = on(&d, st, "triggered");
            if pw && !t { schedule(s, p, st, 4, NORMAL); set_block(s, p, with(&d, st, "triggered", "true"), 2, REC); }
            else if !pw && t { set_block(s, p, with(&d, with(&d, st, "triggered", "false"), "crafting", "false"), 2, REC); }
        }
        _ => {}
    }
}
/// BlockBehaviour.updateShape (the components' own rules; the fluid part ran before).
pub(super) fn update_shape(s: &mut Sim, p: P, st: u16, dir: usize, nst: u16, np: P) -> u16 {
    let d = s.d.clone();
    let n = nm(&d, st);
    match n {
        // DoorBlock.updateShape: the other half's cell copies that half (any door, its type included) or the half goes; the lower half needs a
        // sturdy top below
        _ if door(n) => {
            let lower = pr(&d, st, "half") == "lower";
            if dir >> 1 != 0 || lower != (dir == UP) {
                if lower && dir == DOWN && !sturdy(&d, get(s, off(p, DOWN)), UP, false) { d.air } else { st }
            } else if door(nm(&d, nst)) && pr(&d, nst, "half") != pr(&d, st, "half") { with(&d, nst, "half", pr(&d, st, "half")) } else { d.air }
        }
        // FenceGateBlock.updateShape: in_wall from the walls on its axis' sides
        _ if gate(n) => {
            if dir >> 1 == 0 || (cw(facing(&d, st)) >> 1) != (dir >> 1) { return st; }
            let w = wall(nm(&d, nst)) || wall(nm(&d, get(s, off(p, opp(dir)))));
            with(&d, st, "in_wall", tf(w))
        }
        // BasePressurePlateBlock.updateShape / canSurvive: a rigid or centre-sturdy top below
        _ if plate(n) => if dir == DOWN && !(d.sturdy_rigid(nst, UP) || sturdy(&d, nst, UP, true)) { d.air } else { st },
        // TripWireBlock.updateShape: each side connects to a string or a hook facing it
        "tripwire" => if dir >> 1 != 0 { with(&d, st, DIR[dir], tf(string_connects(&d, nst, dir))) } else { st },
        // SoulSandBlock / MagmaBlock.updateShape: water above schedules the column's update (20 ticks)
        "soul_sand" | "magma_block" => { if dir == UP && nm(&d, nst) == "water" { schedule_block(s, p, st, 20); } st }
        // BubbleColumnBlock.updateShape (its water tick is fluid.rs'): no column base below, a change below, or water above to extend into
        "bubble_column" => {
            let below = get(s, off(p, DOWN));
            let survive = matches!(nm(&d, below), "bubble_column" | "magma_block" | "soul_sand");
            if !survive || dir == DOWN || (dir == UP && nm(&d, nst) != "bubble_column" && column_fits(&d, nst)) { schedule_block(s, p, st, 5); }
            st
        }
        // TripWireHookBlock.updateShape / canSurvive: the sturdy face behind it
        "tripwire_hook" => if dir == opp(facing(&d, st)) && !sturdy(&d, nst, facing(&d, st), false) { d.air } else { st },
        // NoteBlock.updateShape: the instrument again from above and below
        "note_block" => if dir >> 1 == 0 { with(&d, st, "instrument", instrument_at(s, p)) } else { st },
        // ScaffoldingBlock.updateShape: a tick in 1 (the water part ran before), the state as it is
        "scaffolding" => { schedule_block(s, p, st, 1); st }
        // PointedDripstoneBlock.updateShape for a neighbour above or below: the thickness again (calculateDripstoneThickness with merge = the
        // state is TIP_MERGE). The branch where it no longer survives schedules the tick that drops a stalactite or breaks a stalagmite
        // (dripstone.rs, unit DT9).
        "pointed_dripstone" => {
            if dir >> 1 != 0 { return st; }
            let tip = pr(&d, st, "vertical_direction").to_string();
            let tipd = if tip == "up" { UP } else { DOWN };
            let behind = get(s, off(p, opp(tipd)));
            let survives = sturdy(&d, behind, tipd, false) || (nm(&d, behind) == "pointed_dripstone" && pr(&d, behind, "vertical_direction") == tip);
            // a stalactite with its tick waiting keeps its state; one that cannot survive gets its tick (2, a stalagmite 1) (unit DT9)
            if tipd == DOWN && s.rs.ticks.has_scheduled(p, ty(&d, st)) { return st; }
            if dir == opp(tipd) && !survives { schedule(s, p, st, if tipd == DOWN { 2 } else { 1 }, NORMAL); return st; }
            let merge = pr(&d, st, "thickness") == "tip_merge";
            with(&d, st, "thickness", dripstone_thickness(s, p, &tip, merge))
        }
        _ => { let _ = np; st }
    }
}
/// onPlace of the components (`old`: the state replaced).
pub(super) fn on_place(s: &mut Sim, p: P, st: u16, old: u16, moving: bool) {
    let d = s.d.clone();
    let n = nm(&d, st);
    let same = nm(&d, old) == n;
    match n {
        _ if rail(n) => if !same {
            // BaseRailBlock.onPlace -> updateState(state, level, pos, movedByPiston); DetectorRailBlock also checkPressed
            let u = rail_update_state(s, p, st, moving);
            if n == "detector_rail" { detector_check(s, p, u); }
        },
        "tripwire" => if !same { string_update_source(s, p, st); },                                 // TripWireBlock.onPlace
        "scaffolding" => schedule_block(s, p, st, 1),                                                // ScaffoldingBlock.onPlace
        "soul_sand" | "magma_block" => schedule_block(s, p, st, 20),                                 // SoulSandBlock / MagmaBlock.onPlace
        "target" | "lightning_rod" => if !same {
            // TargetBlock / LightningRodBlock.onPlace: a powered state with no tick waiting turns off (flags 18)
            let pw = if n == "target" { power(&d, st) > 0 } else { on(&d, st, "powered") };
            if pw && !has_scheduled(s, p, st) { let u = if n == "target" { with(&d, st, "power", "0") } else { with(&d, st, "powered", "false") }; set_block(s, p, u, 18, REC); }
        },
        _ if bulb(n) => if !same { bulb_flip(s, p, st); },                                          // CopperBulbBlock.onPlace
        _ => {}
    }
}
/// onRemove of the components (`new`: the state replacing it).
pub(super) fn on_remove(s: &mut Sim, p: P, st: u16, new: u16, moving: bool) {
    let d = s.d.clone();
    let n = nm(&d, st);
    let same = nm(&d, new) == n;
    let src = ty(&d, st);
    match n {
        // BaseRailBlock.onRemove
        _ if rail(n) => if !moving {
            if pr(&d, st, "shape").starts_with("ascending") { update_neighbors_at(s, off(p, UP), src); }
            if straight(n) { update_neighbors_at(s, p, src); update_neighbors_at(s, off(p, DOWN), src); }
        },
        _ if plate(n) => if !moving && !same && plate_signal(&d, st) > 0 { update_neighbors_at(s, p, src); update_neighbors_at(s, off(p, DOWN), src); },
        "tripwire" => if !moving && !same { string_update_source(s, p, with(&d, st, "powered", "true")); },
        // TripWireHookBlock.onRemove
        "tripwire_hook" => if !moving && !same {
            let (att, pw) = (on(&d, st, "attached"), on(&d, st, "powered"));
            if att || pw { hook_calculate(s, p, st, true, false, -1, None); }
            if pw { update_neighbors_at(s, p, src); update_neighbors_at(s, off(p, opp(facing(&d, st))), src); }
        },
        "lightning_rod" => if !same && on(&d, st, "powered") { update_neighbors_at(s, off(p, opp(facing(&d, st))), src); },
        "lectern" => if !same && on(&d, st, "powered") { update_neighbors_at(s, off(p, DOWN), src); },
        _ => {}
    }
    if !same && matches!(n, "chest" | "trapped_chest" | "barrel") { s.rs.openers.remove(&p); }
}
/// Block.tick of a scheduled tick.
pub(super) fn tick(s: &mut Sim, p: P, st: u16) {
    let d = s.d.clone();
    let n = nm(&d, st);
    match n {
        // BasePressurePlateBlock.tick
        _ if plate(n) => { let i = plate_signal(&d, st); if i > 0 { plate_check(s, p, st, i); } }
        "tripwire" => if on(&d, get(s, p), "powered") { string_check(s, p); },
        "tripwire_hook" => hook_calculate(s, p, st, false, true, -1, None),
        // SoulSandBlock / MagmaBlock.tick: the column above; BubbleColumnBlock.tick: the column from here with the block below
        "soul_sand" | "magma_block" => bubble_update(s, off(p, UP), st),
        "bubble_column" => { let b = get(s, off(p, DOWN)); bubble_update(s, p, b) }
        "detector_rail" => if on(&d, st, "powered") { detector_check(s, p, st); },
        "target" => if power(&d, st) != 0 { set_block(s, p, with(&d, st, "power", "0"), 3, REC); },
        "lightning_rod" => { set_block(s, p, with(&d, st, "powered", "false"), 3, REC); update_neighbors_at(s, off(p, opp(facing(&d, st))), ty(&d, st)); }
        "lectern" => { set_block(s, p, with(&d, st, "powered", "false"), 3, REC); update_neighbors_at(s, off(p, DOWN), ty(&d, st)); }   // LecternBlock.changePowered
        // CrafterBlock.tick -> dispenseFrom: the server crafts (it keeps no crafter Items yet: nothing to craft)
        "crafter" => s.rs.out.push(Effect::Craft(p)),
        "chest" | "trapped_chest" | "barrel" => openers_recheck(s, p, st),
        // SculkSensorBlock.tick: ACTIVE -> deactivate (COOLDOWN, power 0, 10 ticks, the neighbours and below); COOLDOWN -> INACTIVE
        "sculk_sensor" | "calibrated_sculk_sensor" => match pr(&d, st, "sculk_sensor_phase") {
            "active" => {
                let u = with(&d, with(&d, st, "sculk_sensor_phase", "cooldown"), "power", "0");
                set_block(s, p, u, 3, REC);
                schedule(s, p, u, 10, NORMAL);
                let t = ty(&d, u); update_neighbors_at(s, p, t); update_neighbors_at(s, off(p, DOWN), t);
            }
            "cooldown" => { set_block(s, p, with(&d, st, "sculk_sensor_phase", "inactive"), 3, REC); }
            _ => {}
        },
        // SculkShriekerBlock.tick: SHRIEKING off, then tryRespond (serve/mob/boss/shrieker.rs)
        "sculk_shrieker" => if on(&d, st, "shrieking") { set_block(s, p, with(&d, st, "shrieking", "false"), 3, REC); s.rs.out.push(Effect::Shriek(p)); },
        // BigDripleafBlock.tick (unit DT11): powered back to NONE (resetTilt), else UNSTABLE -> PARTIAL (next in 10 ticks), PARTIAL -> FULL (100),
        // FULL -> NONE; setTilt sets the block with flag 2
        "big_dripleaf" => {
            let t = pr(&d, st, "tilt");
            let next = if has_neighbor_signal(s, p) { "none" } else { match t { "unstable" => "partial", "partial" => "full", "full" => "none", _ => t } };
            if next != t { let st2 = with(&d, st, "tilt", next); set_block(s, p, st2, 2, REC); if next == "partial" { schedule_block(s, p, st2, 10); } else if next == "full" { schedule_block(s, p, st2, 100); } }
        }
        // ScaffoldingBlock.tick: distance and bottom again; at 7 it falls (FallingBlockEntity.fall) when it was 7 already, else breaks with drops
        "scaffolding" => {
            let i = scaffold_distance(s, p);
            let st2 = with(&d, with(&d, st, "distance", &i.to_string()), "bottom", tf(scaffold_bottom(s, p, i)));
            if i == 7 { if pr(&d, st, "distance") == "7" { crate::gravity::fall(s, p, st2); } else { destroy_block(s, p, true, REC); } }
            else if st != st2 { set_block(s, p, st2, 3, REC); }
        }
        _ => {}
    }
}
/// getStateForPlacement where it reads the world.
pub(super) fn placement(s: &Sim, p: P, st: u16) -> u16 {
    let d = &s.d;
    let n = nm(d, st);
    let sig = || has_neighbor_signal(s, p);
    match n {
        // DoorBlock.getStateForPlacement (POWERED = OPEN = a signal at either cell); the upper half is setPlacedBy's copy of the lower one
        _ if door(n) => {
            if pr(d, st, "half") == "upper" {
                let b = get(s, off(p, DOWN));
                if nm(d, b) == n && pr(d, b, "half") == "lower" { return with(d, b, "half", "upper"); }
                return st;
            }
            let pw = sig() || has_neighbor_signal(s, off(p, UP));
            with(d, with(d, st, "powered", tf(pw)), "open", tf(pw))
        }
        _ if trapdoor(n) => if sig() { with(d, with(d, st, "open", "true"), "powered", "true") } else { with(d, with(d, st, "open", "false"), "powered", "false") },
        _ if gate(n) => { let pw = sig(); with(d, with(d, st, "open", tf(pw)), "powered", tf(pw)) }
        "note_block" => with(d, with(d, with(d, st, "powered", "false"), "note", "0"), "instrument", instrument_at(s, p)),
        "tripwire" => {
            let mut u = d.bid("tripwire");
            for h in [NORTH, EAST, SOUTH, WEST] { u = with(d, u, DIR[h], tf(string_connects(d, get(s, off(p, h)), h))); }
            u
        }
        "tripwire_hook" => with(d, with(d, st, "powered", "false"), "attached", "false"),
        "crafter" => with(d, with(d, st, "triggered", tf(sig())), "crafting", "false"),
        _ if plate(n) => if weighted(n) { with(d, st, "power", "0") } else { with(d, st, "powered", "false") },
        _ => st,
    }
}
/// setPlacedBy after a player placed `st` at p.
pub(super) fn placed_by(s: &mut Sim, p: P, st: u16) {
    match nm(&s.d.clone(), st) {
        "tripwire_hook" => hook_calculate(s, p, st, false, false, -1, None),                       // TripWireHookBlock.setPlacedBy
        "crafter" => if on(&s.d, st, "triggered") { schedule(s, p, st, 4, NORMAL); },             // CrafterBlock.setPlacedBy
        "wither_skeleton_skull" | "wither_skeleton_wall_skull" => s.rs.out.push(Effect::Wither(p)),   // WitherSkullBlock.setPlacedBy (serve/mob/boss/)
        _ => {}
    }
}
/// useWithoutItem of the components; `look`: the player's horizontal facing (Entity.getDirection). False when the click is not theirs.
pub(super) fn use_block(s: &mut Sim, p: P, st: u16, look: Option<usize>) -> bool {
    let d = s.d.clone();
    let n = nm(&d, st);
    match n {
        // DoorBlock.useWithoutItem: not iron (BlockSetType.canOpenByHand), OPEN cycled with flags 10
        _ if door(n) => { if n == "iron_door" { return false; } set_block(s, p, with(&d, st, "open", tf(!on(&d, st, "open"))), 10, REC); }
        // TrapDoorBlock.toggle: flags 2
        _ if trapdoor(n) => {
            if n == "iron_trapdoor" { return false; }
            let u = with(&d, st, "open", tf(!on(&d, st, "open")));
            set_block(s, p, u, 2, REC);
            water_tick(s, p, u);
        }
        // FenceGateBlock.useWithoutItem: closing keeps the facing; opening faces the player's way when the gate faced the player
        _ if gate(n) => {
            let u = if on(&d, st, "open") { with(&d, st, "open", "false") } else {
                let f = match look { Some(l) if facing(&d, st) == opp(l) => with(&d, st, "facing", DIR[l]), _ => st };
                with(&d, f, "open", "true")
            };
            set_block(s, p, u, 10, REC);
        }
        // NoteBlock.useWithoutItem: the note cycled (0..24) with flags 3, then playNote
        "note_block" => {
            let k = (pr(&d, st, "note").parse::<usize>().unwrap_or(0) + 1) % 25;
            let u = with(&d, st, "note", &k.to_string());
            set_block(s, p, u, 3, REC);
            play_note(s, p, u);
        }
        // DaylightDetectorBlock.useWithoutItem: INVERTED cycled with flags 2, then updateSignalStrength
        "daylight_detector" => { let u = with(&d, st, "inverted", tf(!on(&d, st, "inverted"))); set_block(s, p, u, 2, REC); daylight_update(s, p, u); }
        _ => return false,
    }
    true
}

// ---- doors, trapdoors, gates ----
/// The water tick a waterlogged trapdoor schedules when it changes (TrapDoorBlock: scheduleTick(pos, Fluids.WATER, 5)).
fn water_tick(s: &mut Sim, p: P, st: u16) { if s.fluids && on(&s.d, st, "waterlogged") { let dl = s.fl.delay(crate::fluid::Fl::Water); schedule_fluid(s, p, 0, dl); } }

// ---- rails (BaseRailBlock, RailState, RailBlock, PoweredRailBlock, DetectorRailBlock) ----
/// RailState.updateConnections: the two cells a shape joins.
fn rail_links(p: P, shape: &str) -> Vec<P> {
    let (n, s_, w, e) = (off(p, NORTH), off(p, SOUTH), off(p, WEST), off(p, EAST));
    match shape {
        "north_south" => vec![n, s_],
        "east_west" => vec![w, e],
        "ascending_east" => vec![w, off(e, UP)],
        "ascending_west" => vec![off(w, UP), e],
        "ascending_north" => vec![off(n, UP), s_],
        "ascending_south" => vec![n, off(s_, UP)],
        "south_east" => vec![e, s_],
        "south_west" => vec![w, s_],
        "north_west" => vec![w, n],
        "north_east" => vec![e, n],
        _ => vec![],
    }
}
/// RailState: a rail at `pos` with its state and connections.
#[derive(Clone)]
struct Rail { pos: P, state: u16, straight: bool, links: Vec<P> }
impl Rail {
    fn new(d: &Data, pos: P, st: u16) -> Rail { Rail { pos, state: st, straight: straight(nm(d, st)), links: rail_links(pos, pr(d, st, "shape")) } }
    fn has_link(&self, q: P) -> bool { self.links.iter().any(|l| l[0] == q[0] && l[2] == q[2]) }
    fn connects_to(&self, o: &Rail) -> bool { self.has_link(o.pos) }
    fn can_connect_to(&self, o: &Rail) -> bool { self.connects_to(o) || self.links.len() != 2 }
}
fn is_rail_at(s: &Sim, q: P) -> bool { rail(nm(&s.d, get(s, q))) }
/// RailState.getRail: a rail at q, or above it, or below it.
fn get_rail(s: &Sim, q: P) -> Option<Rail> {
    for c in [q, off(q, UP), off(q, DOWN)] { let st = get(s, c); if rail(nm(&s.d, st)) { return Some(Rail::new(&s.d, c, st)); } }
    None
}
/// RailState.hasRail.
fn has_rail(s: &Sim, q: P) -> bool { is_rail_at(s, q) || is_rail_at(s, off(q, UP)) || is_rail_at(s, off(q, DOWN)) }
/// RailState.removeSoftConnections.
fn remove_soft(s: &Sim, r: &mut Rail) {
    let mut i = 0;
    while i < r.links.len() {
        match get_rail(s, r.links[i]) { Some(o) if o.connects_to(r) => { r.links[i] = o.pos; i += 1; } _ => { r.links.remove(i); } }
    }
}
/// RailState.countPotentialConnections.
fn potential(s: &Sim, r: &Rail) -> usize { HORIZ.iter().filter(|&&h| has_rail(s, off(r.pos, h))).count() }
/// RailState.hasNeighborRail.
fn neighbour_rail(s: &Sim, r: &Rail, q: P) -> bool { match get_rail(s, q) { Some(mut o) => { remove_soft(s, &mut o); o.can_connect_to(r) } None => false } }
/// The shape from the four link flags, as connectTo and place pick it, then the ascending check.
fn ascend(s: &Sim, p: P, shape: &'static str) -> &'static str {
    let up = |h: usize| is_rail_at(s, off(off(p, h), UP));
    match shape {
        "north_south" => if up(SOUTH) { "ascending_south" } else if up(NORTH) { "ascending_north" } else { shape },
        "east_west" => if up(WEST) { "ascending_west" } else if up(EAST) { "ascending_east" } else { shape },
        _ => shape,
    }
}
/// RailState.connectTo: the link added, the shape from the links, setBlock flags 3.
fn connect_to(s: &mut Sim, r: &mut Rail, o: &Rail) {
    r.links.push(o.pos);
    let (n, so, w, e) = (r.has_link(off(r.pos, NORTH)), r.has_link(off(r.pos, SOUTH)), r.has_link(off(r.pos, WEST)), r.has_link(off(r.pos, EAST)));
    let mut sh: Option<&'static str> = None;
    if n || so { sh = Some("north_south"); }
    if w || e { sh = Some("east_west"); }
    if !r.straight {
        if so && e && !n && !w { sh = Some("south_east"); }
        if so && w && !n && !e { sh = Some("south_west"); }
        if n && w && !so && !e { sh = Some("north_west"); }
        if n && e && !so && !w { sh = Some("north_east"); }
    }
    let sh = sh.map(|x| ascend(s, r.pos, x)).unwrap_or("north_south");
    r.state = with(&s.d, r.state, "shape", sh);
    set_block(s, r.pos, r.state, 3, REC);
}
/// RailState.place(powered, always, shape): the shape from the neighbouring rails that can take a link; the rail set (always, or when it
/// changed) and its new links connected back.
fn rail_place(s: &mut Sim, r: &mut Rail, powered: bool, always: bool, cur: &'static str) -> u16 {
    let p = r.pos;
    let (b3, b4, b5, b6) = (neighbour_rail(s, r, off(p, NORTH)), neighbour_rail(s, r, off(p, SOUTH)), neighbour_rail(s, r, off(p, WEST)), neighbour_rail(s, r, off(p, EAST)));
    let mut sh: Option<&'static str> = None;
    let (b7, b8) = (b3 || b4, b5 || b6);
    if b7 && !b8 { sh = Some("north_south"); }
    if b8 && !b7 { sh = Some("east_west"); }
    let (b9, b10, b11, b12) = (b4 && b6, b4 && b5, b3 && b6, b3 && b5);
    if !r.straight {
        if b9 && !b3 && !b5 { sh = Some("south_east"); }
        if b10 && !b3 && !b6 { sh = Some("south_west"); }
        if b12 && !b4 && !b6 { sh = Some("north_west"); }
        if b11 && !b4 && !b5 { sh = Some("north_east"); }
    }
    if sh.is_none() {
        if b7 && b8 { sh = Some(cur); } else if b7 { sh = Some("north_south"); } else if b8 { sh = Some("east_west"); }
        if !r.straight {
            if powered {
                if b9 { sh = Some("south_east"); } if b10 { sh = Some("south_west"); } if b11 { sh = Some("north_east"); } if b12 { sh = Some("north_west"); }
            } else {
                if b12 { sh = Some("north_west"); } if b11 { sh = Some("north_east"); } if b10 { sh = Some("south_west"); } if b9 { sh = Some("south_east"); }
            }
        }
    }
    let sh = sh.map(|x| ascend(s, p, x)).unwrap_or(cur);
    r.links = rail_links(p, sh);
    r.state = with(&s.d, r.state, "shape", sh);
    if always || get(s, p) != r.state {
        set_block(s, p, r.state, 3, REC);
        for i in 0..r.links.len() {
            if let Some(mut o) = get_rail(s, r.links[i]) {
                remove_soft(s, &mut o);
                if o.can_connect_to(r) { connect_to(s, &mut o, r); }
            }
        }
    }
    r.state
}
fn shape_static(v: &str) -> &'static str {
    ["north_south", "east_west", "ascending_east", "ascending_west", "ascending_north", "ascending_south", "south_east", "south_west", "north_west", "north_east"]
        .into_iter().find(|x| *x == v).unwrap_or("north_south")
}
/// BaseRailBlock.updateDir.
fn rail_update_dir(s: &mut Sim, p: P, st: u16, always: bool) -> u16 {
    let mut r = Rail::new(&s.d, p, st);
    let cur = shape_static(pr(&s.d, st, "shape"));
    let pw = has_neighbor_signal(s, p);
    rail_place(s, &mut r, pw, always, cur)
}
/// BaseRailBlock.updateState(state, level, pos, movedByPiston): updateDir(always), then a straight rail's own neighborChanged with that state.
fn rail_update_state(s: &mut Sim, p: P, st: u16, _moving: bool) -> u16 {
    let u = rail_update_dir(s, p, st, true);
    if straight(nm(&s.d, st)) { let src = ty(&s.d, st); add(s, Upd::Full { at: p, state: u, src }); }
    u
}
/// BaseRailBlock.neighborChanged: still this rail: dropped without a rigid floor (or the slope's rigid block), else updateState(…, block).
fn rail_neighbor_changed(s: &mut Sim, p: P, st: u16, src: u16) {
    let d = s.d.clone();
    let n = nm(&d, st);
    if nm(&d, get(s, p)) != n { return; }
    let shape = pr(&d, st, "shape");
    let rigid = |s: &Sim, q: P| d.sturdy_rigid(get(s, q), UP);
    let gone = !rigid(s, off(p, DOWN)) || match shape {
        "ascending_east" => !rigid(s, off(p, EAST)), "ascending_west" => !rigid(s, off(p, WEST)),
        "ascending_north" => !rigid(s, off(p, NORTH)), "ascending_south" => !rigid(s, off(p, SOUTH)), _ => false,
    };
    if gone { s.rs.out.push(Effect::Drop(p, st)); remove_block(s, p, false); return; }
    match n {
        // RailBlock.updateState: a signal source's update re-shapes a rail with three possible links
        "rail" => if d.fact(src).source && potential(s, &Rail::new(&d, p, st)) == 3 { rail_update_dir(s, p, st, false); },
        // PoweredRailBlock.updateState (powered and activator rails)
        "powered_rail" | "activator_rail" => {
            let pw = on(&d, st, "powered");
            let want = has_neighbor_signal(s, p) || find_rail_signal(s, p, st, true, 0) || find_rail_signal(s, p, st, false, 0);
            if want != pw {
                set_block(s, p, with(&d, st, "powered", tf(want)), 3, REC);
                let me = ty(&d, st);
                update_neighbors_at(s, off(p, DOWN), me);
                if shape.starts_with("ascending") { update_neighbors_at(s, off(p, UP), me); }
            }
        }
        _ => {}
    }
}
/// PoweredRailBlock.findPoweredRailSignal: along the rail (`fwd`: +z / -x first), at most 8 rails.
fn find_rail_signal(s: &Sim, p: P, st: u16, fwd: bool, i: i32) -> bool {
    if i >= 8 { return false; }
    let (mut x, mut y, mut z) = (p[0], p[1], p[2]);
    let mut below = true;
    let mut sh = pr(&s.d, st, "shape");
    match sh {
        "north_south" => if fwd { z += 1 } else { z -= 1 },
        "east_west" => if fwd { x -= 1 } else { x += 1 },
        "ascending_east" => { if fwd { x -= 1 } else { x += 1; y += 1; below = false; } sh = "east_west"; }
        "ascending_west" => { if fwd { x -= 1; y += 1; below = false; } else { x += 1 } sh = "east_west"; }
        "ascending_north" => { if fwd { z += 1 } else { z -= 1; y += 1; below = false; } sh = "north_south"; }
        "ascending_south" => { if fwd { z += 1; y += 1; below = false; } else { z -= 1 } sh = "north_south"; }
        _ => {}
    }
    same_rail_with_power(s, [x, y, z], st, fwd, i, sh) || (below && same_rail_with_power(s, [x, y - 1, z], st, fwd, i, sh))
}
/// PoweredRailBlock.isSameRailWithPower.
fn same_rail_with_power(s: &Sim, q: P, me: u16, fwd: bool, i: i32, sh: &str) -> bool {
    let d = &s.d;
    let st = get(s, q);
    if nm(d, st) != nm(d, me) { return false; }
    let sh2 = pr(d, st, "shape");
    if sh == "east_west" && matches!(sh2, "north_south" | "ascending_north" | "ascending_south") { return false; }
    if sh == "north_south" && matches!(sh2, "east_west" | "ascending_east" | "ascending_west") { return false; }
    if !on(d, st, "powered") { return false; }
    has_neighbor_signal(s, q) || find_rail_signal(s, q, st, fwd, i + 1)
}
/// DetectorRailBlock.checkPressed: no minecarts in serve, so never pressed (a powered one from a command turns off); the comparators re-read.
fn detector_check(s: &mut Sim, p: P, st: u16) {
    let d = s.d.clone();
    if !d.sturdy_rigid(get(s, off(p, DOWN)), UP) { return; }
    // getInteractingMinecartOfType over getSearchBB (Rs.carts: serve's minecarts)
    let pressed = s.rs.carts.iter().any(|c| crate::fluid::meets(&c.0, &detector_box(p)));
    let me = ty(&d, st);
    if pressed && !on(&d, st, "powered") {
        let u = with(&d, st, "powered", "true");
        set_block(s, p, u, 3, REC);
        for q in rail_links(p, pr(&d, u, "shape")) { let qs = get(s, q); let src = ty(&d, qs); add(s, Upd::Full { at: q, state: qs, src }); }
        update_neighbors_at(s, p, me); update_neighbors_at(s, off(p, DOWN), me);
    }
    if !pressed && on(&d, st, "powered") {
        let u = with(&d, st, "powered", "false");
        set_block(s, p, u, 3, REC);
        // updatePowerToConnected: a FullNeighborUpdate of each linked cell with its own block
        for q in rail_links(p, pr(&d, u, "shape")) { let qs = get(s, q); let src = ty(&d, qs); add(s, Upd::Full { at: q, state: qs, src }); }
        update_neighbors_at(s, p, me); update_neighbors_at(s, off(p, DOWN), me);
    }
    if pressed { schedule(s, p, get(s, p), 20, NORMAL); }
    output_update(s, p, me);
}
/// DetectorRailBlock.getSearchBB.
fn detector_box(p: P) -> [f64; 6] { [p[0] as f64 + 0.2, p[1] as f64, p[2] as f64 + 0.2, p[0] as f64 + 0.8, p[1] as f64 + 0.8, p[2] as f64 + 0.8] }
/// DetectorRailBlock.getAnalogOutputSignal: while powered, the reading of the first container minecart in the search box.
pub(super) fn detector_analog(s: &Sim, p: P) -> i32 {
    if !on(&s.d, get(s, p), "powered") { return 0; }
    s.rs.carts.iter().find(|c| c.1 >= 0 && crate::fluid::meets(&c.0, &detector_box(p))).map_or(0, |c| c.1)
}

// ---- pressure plates, tripwire (entities) ----
/// The entities serve has whose box meets `bx` (BasePressurePlateBlock.getEntityCount, Level.getEntities with NO_SPECTATORS): the players
/// (Rs.bodies, LivingEntity) and, unless `living`, the item entities.
fn entities_in(s: &Sim, bx: &[f64; 6], living: bool) -> usize {
    let n = s.rs.bodies.iter().filter(|b| crate::fluid::meets(&b.1, bx)).count();
    if living { return n; }
    n + s.fl.items.iter().filter(|e| e.n > 0 && crate::fluid::meets(&crate::fluid::bbox(e.pos), bx)).count()
}
fn cell_box(p: P, b: [f64; 6]) -> [f64; 6] { [p[0] as f64 + b[0], p[1] as f64 + b[1], p[2] as f64 + b[2], p[0] as f64 + b[3], p[1] as f64 + b[4], p[2] as f64 + b[5]] }
/// PressurePlateBlock / WeightedPressurePlateBlock.getSignalStrength over TOUCH_AABB.
fn plate_strength(s: &Sim, p: P, n: &str) -> i32 {
    let bx = cell_box(p, [0.0625, 0.0, 0.0625, 0.9375, 0.25, 0.9375]);
    if weighted(n) {
        let max = if n == "light_weighted_pressure_plate" { 15 } else { 150 };
        let i = entities_in(s, &bx, false).min(max);
        if i > 0 { let f = i.min(max) as f32 / max as f32; let x = f * 15.0; let k = x as i32; if x > k as f32 { k + 1 } else { k } } else { 0 }
    } else {
        let mobs = matches!(n, "stone_pressure_plate" | "polished_blackstone_pressure_plate");      // BlockSetType sensitivity MOBS
        if entities_in(s, &bx, mobs) > 0 { 15 } else { 0 }
    }
}
/// BasePressurePlateBlock.checkPressed.
fn plate_check(s: &mut Sim, p: P, st: u16, i: i32) {
    let d = s.d.clone();
    let n = nm(&d, st);
    let j = plate_strength(s, p, n);
    if i != j {
        let u = if weighted(n) { with(&d, st, "power", POW[j.clamp(0, 15) as usize]) } else { with(&d, st, "powered", tf(j > 0)) };
        set_block(s, p, u, 2, REC);
        let me = ty(&d, st);
        update_neighbors_at(s, p, me); update_neighbors_at(s, off(p, DOWN), me);
    }
    if j > 0 { schedule(s, p, st, if weighted(n) { 10 } else { 20 }, NORMAL); }
}
/// TripWireBlock.shouldConnectTo.
fn string_connects(d: &Data, nst: u16, dir: usize) -> bool {
    match nm(d, nst) { "tripwire_hook" => facing(d, nst) == opp(dir), "tripwire" => true, _ => false }
}
/// TripWireBlock.updateSource: the hooks south and west along the string (41 cells at most) recalculate.
fn string_update_source(s: &mut Sim, p: P, st: u16) {
    let d = s.d.clone();
    for dir in [SOUTH, WEST] {
        for i in 1..42 {
            let q = off_n(p, dir, i);
            let qs = get(s, q);
            if nm(&d, qs) == "tripwire_hook" { if facing(&d, qs) == opp(dir) { hook_calculate(s, q, qs, false, true, i, Some(st)); } break; }
            if nm(&d, qs) != "tripwire" { break; }
        }
    }
}
/// TripWireBlock.checkPressed: any entity in the string's shape (attached: 1/16 to 2.5/16 high, else half a block).
fn string_check(s: &mut Sim, p: P) {
    let d = s.d.clone();
    let st = get(s, p);
    if nm(&d, st) != "tripwire" { return; }
    let pw = on(&d, st, "powered");
    let bx = cell_box(p, if on(&d, st, "attached") { [0.0, 0.0625, 0.0, 1.0, 0.15625, 1.0] } else { [0.0, 0.0, 0.0, 1.0, 0.5, 1.0] });
    let hit = entities_in(s, &bx, false) > 0;
    if hit != pw {
        let u = with(&d, st, "powered", tf(hit));
        set_block(s, p, u, 3, REC);
        string_update_source(s, p, u);
    }
    if hit { schedule(s, p, st, 10, NORMAL); }
}
/// A sound's pitch from Level.random. Level.destroyBlock pops its drops before setBlock runs onRemove, but here the drops wait in `out`
/// (the server pops them): with a drop waiting the draw waits behind it (Effect::Draw), so the level's random sees vanilla's order.
fn pitch_draw(s: &mut Sim) {
    if s.rs.out.iter().any(|e| matches!(e, Effect::Drop(..))) { s.rs.out.push(Effect::Draw); } else { let _ = s.rt.random.next_float(); }
}
/// TripWireHookBlock.calculateState(level, pos, state, removing, notify, i, the string at distance i).
fn hook_calculate(s: &mut Sim, p: P, st: u16, removing: bool, notify_: bool, i: i32, string: Option<u16>) {
    let d = s.d.clone();
    if nm(&d, st) != "tripwire_hook" { return; }
    let dir = facing(&d, st);
    let was_att = on(&d, st, "attached");
    let mut att = !removing;
    let mut pw = false;
    let mut j = 0;
    let mut cells: [Option<u16>; 42] = [None; 42];
    let hook = d.bid("tripwire_hook");
    for k in 1..42 {
        let q = off_n(p, dir, k);
        let mut s3 = get(s, q);
        if nm(&d, s3) == "tripwire_hook" { if facing(&d, s3) == opp(dir) { j = k; } break; }
        if nm(&d, s3) != "tripwire" && k != i { cells[k as usize] = None; att = false; }
        else {
            if k == i { s3 = string.unwrap_or(s3); }
            let armed = !on(&d, s3, "disarmed");
            pw |= armed && on(&d, s3, "powered");
            cells[k as usize] = Some(s3);
            if k == i { schedule(s, p, st, 10, NORMAL); att &= armed; }
        }
    }
    att &= j > 1;
    pw &= att;
    let st4 = with(&d, with(&d, hook, "attached", tf(att)), "powered", tf(pw));
    // TripWireHookBlock.emitState(pos, attached, powered, wasAttached, wasPowered): click on / click off / attach come first; the detach
    // sound (and its draw) only when the power is unchanged and the hook lets go (unit DT3, the real server's Level.random trace)
    let detach = pw == on(&d, st, "powered") && !att && was_att;
    if j > 0 {
        let q = off_n(p, dir, j);
        set_block(s, q, with(&d, st4, "facing", DIR[opp(dir)]), 3, REC);
        update_neighbors_at(s, q, hook); update_neighbors_at(s, off(q, dir), hook);           // notifyNeighbors(block, level, pos, opposite)
        if detach { pitch_draw(s); }
    }
    // emitState at this hook: only TRIPWIRE_DETACH's pitch draws (1.2F / (level.random.nextFloat() * 0.2F + 0.9F))
    if detach { pitch_draw(s); }
    if !removing {
        set_block(s, p, with(&d, st4, "facing", DIR[dir]), 3, REC);
        if notify_ { update_neighbors_at(s, p, hook); update_neighbors_at(s, off(p, opp(dir)), hook); }
    }
    if was_att != att {
        for l in 1..j { if let Some(c) = cells[l as usize] { set_block(s, off_n(p, dir, l), with(&d, c, "attached", tf(att)), 3, REC); } }
    }
}
/// Entity.checkInsideBlocks -> entityInside of the cell's block for an entity whose box is in it: pressure plates and tripwire (hoppers are
/// the server's).
pub fn inside_cell(s: &mut Sim, c: P) {
    if !s.redstone { return; }
    let d = s.d.clone();
    let st = get(s, c);
    let n = nm(&d, st);
    if plate(n) { let i = plate_signal(&d, st); if i == 0 { plate_check(s, c, st, 0); } }       // BasePressurePlateBlock.entityInside
    else if n == "tripwire" && !on(&d, st, "powered") { string_check(s, c); }                   // TripWireBlock.entityInside
    else if n == "detector_rail" && !on(&d, st, "powered") { detector_check(s, c, st); }         // DetectorRailBlock.entityInside (minecarts)
}
/// The blocks whose entityInside the redstone runs.
pub fn triggers(n: &str) -> bool { plate(n) || n == "tripwire" }

// ---- note blocks, bells, bulbs ----
fn instruments() -> &'static HashMap<String, String> {
    static T: OnceLock<HashMap<String, String>> = OnceLock::new();
    T.get_or_init(|| include_str!("../data/instruments-1.21.1.txt").lines().filter_map(|l| l.split_once(' ')).map(|(a, b)| (a.to_string(), b.to_string())).collect())
}
fn instrument(d: &Data, st: u16) -> &'static str { instruments().get(nm(d, st)).map_or("harp", |x| x.as_str()) }
/// NoteBlockInstrument.worksAboveNoteBlock: the mob heads and custom heads.
fn above_only(i: &str) -> bool { matches!(i, "zombie" | "skeleton" | "creeper" | "dragon" | "wither_skeleton" | "piglin" | "custom_head") }
/// NoteBlock.setInstrument: a head above, else the block below's (harp when that is a head).
fn instrument_at(s: &Sim, p: P) -> &'static str {
    let a = instrument(&s.d, get(s, off(p, UP)));
    if above_only(a) { return a; }
    let b = instrument(&s.d, get(s, off(p, DOWN)));
    if above_only(b) { "harp" } else { b }
}
/// NoteBlock.playNote: the block event (and the NOTE_BLOCK_PLAY game event: no listeners in serve) when a head is on it or the cell above is air.
fn play_note(s: &mut Sim, p: P, st: u16) { if above_only(pr(&s.d, st, "instrument")) || air(&s.d, get(s, off(p, UP))) { block_event(s, p, st, 0, 0); s.rs.out.push(Effect::Note(p)); } }
/// CopperBulbBlock.checkAndFlip: LIT toggles on a rising edge; POWERED follows, flags 3.
fn bulb_flip(s: &mut Sim, p: P, st: u16) {
    let d = s.d.clone();
    let pw = has_neighbor_signal(s, p);
    if pw == on(&d, st, "powered") { return; }
    let u = if !on(&d, st, "powered") { with(&d, st, "lit", tf(!on(&d, st, "lit"))) } else { st };
    set_block(s, p, with(&d, u, "powered", tf(pw)), 3, REC);
}

// ---- daylight detectors ----
/// Mth.cos (the 65,536-entry sine table).
fn mth_cos(f: f32) -> f32 {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    let t = T.get_or_init(|| (0..65536).map(|i| (i as f64 * std::f64::consts::PI * 2.0 / 65536.0).sin() as f32).collect());
    t[((f * 10430.378f32 + 16384.0f32) as i32 & 65535) as usize]
}
/// DimensionType.timeOfDay(dayTime).
fn time_of_day(day: i64) -> f32 {
    let x = day as f64 / 24000.0 - 0.25;
    let d = x - x.floor();
    let e = 0.5 - (d * std::f64::consts::PI).cos() / 2.0;
    (d * 2.0 + e) as f32 / 3.0f32
}
/// Level.updateSkyBrightness in clear weather (rain and thunder 0): skyDarken from the day time.
pub fn sky_darken(day: i64) -> i32 {
    let f = 0.5 + 2.0 * (mth_cos(time_of_day(day) * std::f32::consts::TAU) as f64).clamp(-0.25, 0.25);
    ((1.0 - f) * 11.0) as i32
}
/// The sky light at p (Level.getBrightness(SKY)): the light engine's (light.rs) when the level runs it (`rt.on`); otherwise 15 down the
/// column, less max(1, lightBlock) for each block above that does not let the sky through. No sky light in the Nether.
fn sky_light(s: &mut Sim, p: P) -> i32 {
    if s.fl.nether { return 0; }
    if s.rt.on { return crate::ticking::sky_light(s, p); }
    let mut l = 15;
    for y in (p[1] + 1..crate::tile::MINY + crate::tile::HEIGHT).rev() {
        let f = s.d.fact(get(s, [p[0], y, p[2]]));
        if !f.sky_down { l -= (f.light_block as i32).max(1); if l <= 0 { return 0; } }
    }
    l
}
/// DaylightDetectorBlock.updateSignalStrength.
fn daylight_update(s: &mut Sim, p: P, st: u16) {
    let d = s.d.clone();
    let mut i = sky_light(s, p) - s.rs.sky_darken;
    let mut f = time_of_day(s.rs.day) * std::f32::consts::TAU;                              // Level.getSunAngle(1.0F)
    if on(&d, st, "inverted") { i = 15 - i; }
    else if i > 0 {
        let g = if f < std::f32::consts::PI { 0.0f32 } else { std::f32::consts::TAU };
        f += (g - f) * 0.2f32;
        i = (i as f32 * mth_cos(f) + 0.5).floor() as i32;                                     // Math.round(float)
    }
    let i = i.clamp(0, 15);
    if power(&d, st) != i { set_block(s, p, with(&d, st, "power", POW[i as usize]), 3, REC); }
}
/// DaylightDetectorBlock.tickEntity: every 20 game ticks.
pub(super) fn daylight_tick(s: &mut Sim, p: P) { if s.rs.time % 20 == 0 { let st = get(s, p); if nm(&s.d, st) == "daylight_detector" { daylight_update(s, p, st); } } }

// ---- containers' openers (ContainerOpenersCounter of chests, trapped chests and barrels) ----
/// onOpen / onClose: a barrel's OPEN (BarrelBlockEntity.updateBlockState, flags 3); chests only play a sound.
fn openers_state(s: &mut Sim, p: P, open: bool) { let st = get(s, p); if nm(&s.d, st) == "barrel" { let u = with(&s.d, st, "open", tf(open)); set_block(s, p, u, 3, REC); } }
/// onOpen / onClose's sound (unit h-sound): ChestBlockEntity.playSound (not the LEFT half; the RIGHT half at the middle of the two: the connected
/// direction), BarrelBlockEntity.playSound (half a block out of the facing side), each `level.playSound(null, ..., BLOCKS, 0.5F, level.random.nextFloat() * 0.1F + 0.9F)`.
fn openers_sound(s: &mut Sim, p: P, st: u16, open: bool) {
    let d = s.d.clone();
    let c = [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5];
    let step = |dir: usize| { let q = off(p, dir); [(q[0] - p[0]) as f64, (q[1] - p[1]) as f64, (q[2] - p[2]) as f64] };
    let (pos, name) = match nm(&d, st) {
        "chest" | "trapped_chest" => {
            let ty = pr(&d, st, "type");
            if ty == "left" { return; }
            let mut pos = c;
            if ty == "right" { let v = step(ccw(facing(&d, st))); pos[0] += v[0] * 0.5; pos[2] += v[2] * 0.5; }   // ChestBlock.getConnectedDirection
            (pos, if open { "block.chest.open" } else { "block.chest.close" })
        }
        "barrel" => { let v = step(facing(&d, st)); ([c[0] + v[0] / 2.0, c[1] + v[1] / 2.0, c[2] + v[2] / 2.0], if open { "block.barrel.open" } else { "block.barrel.close" }) }
        _ => return,
    };
    container_sound(s, pos, name);
}
/// A container's open or close sound at `pos`: volume 0.5, the pitch drawn now, or (drops waiting in `out`) when the server pops the effect.
pub fn container_sound(s: &mut Sim, pos: [f64; 3], name: &'static str) {
    let pitch = if s.rs.out.iter().any(|e| matches!(e, Effect::Drop(..))) { None } else { Some(s.rt.random.next_float() * 0.1f32 + 0.9f32) };
    s.rs.out.push(Effect::Sound { pos, name, vol: 0.5, pitch });
}
/// openerCountChanged: ChestBlockEntity.signalOpenCount (block event 1 with the count); a trapped chest also updates itself and the cell below.
fn openers_changed(s: &mut Sim, p: P, st: u16, i: i32, j: i32) {
    let d = s.d.clone();
    let n = nm(&d, st);
    if n == "barrel" { return; }
    block_event(s, p, st, 1, j.clamp(0, 255) as u8);
    if n == "trapped_chest" && i != j { let me = ty(&s.d, st); update_neighbors_at(s, p, me); update_neighbors_at(s, off(p, DOWN), me); }
}
/// ContainerOpenersCounter.incrementOpeners / decrementOpeners (a non-spectator opens or closes the menu of the chest, trapped chest or barrel at p).
pub fn openers(s: &mut Sim, p: P, open: bool) {
    s.rs.time = s.rs.time.max(s.tick);
    let st = get(s, p);
    if !matches!(nm(&s.d, st), "chest" | "trapped_chest" | "barrel") { return; }
    let i = s.rs.openers.get(&p).copied().unwrap_or(0);
    let j = if open { i + 1 } else { i - 1 };
    s.rs.openers.insert(p, j);
    if open && i == 0 { openers_sound(s, p, st, true); openers_state(s, p, true); schedule(s, p, st, 5, NORMAL); }
    if !open && j == 0 { openers_sound(s, p, st, false); openers_state(s, p, false); }
    let st = get(s, p);
    openers_changed(s, p, st, i, j);
}
/// ContainerOpenersCounter.recheckOpeners (ChestBlock / BarrelBlock.tick): the players with the menu open now (Rs.viewers).
fn openers_recheck(s: &mut Sim, p: P, st: u16) {
    let i = s.rs.viewers.get(&p).copied().unwrap_or(0);
    let j = s.rs.openers.get(&p).copied().unwrap_or(0);
    if j != i {
        if i != 0 && j == 0 { openers_sound(s, p, st, true); openers_state(s, p, true); } else if i == 0 { openers_sound(s, p, st, false); openers_state(s, p, false); }
        s.rs.openers.insert(p, i);
    }
    let now = get(s, p);
    openers_changed(s, p, now, j, i);
    if i > 0 { schedule(s, p, st, 5, NORMAL); }
}

// ---- hooks for entities serve does not have yet ----
/// TargetBlock.onProjectileHit: the strength from how near the centre of the face the hit is; 20 ticks for an arrow, 8 for other projectiles.
#[allow(dead_code)]
pub fn target_hit(s: &mut Sim, p: P, hit: [f64; 3], face: usize, arrow: bool) {
    s.rs.time = s.rs.time.max(s.tick);
    let st = get(s, p);
    if nm(&s.d, st) != "target" { return; }
    let fr = |v: f64| (v - v.floor() - 0.5).abs();
    let (dx, dy, dz) = (fr(hit[0]), fr(hit[1]), fr(hit[2]));
    let g = match face >> 1 { 0 => dx.max(dz), 1 => dx.max(dy), _ => dy.max(dz) };
    let i = 1.max((15.0 * ((0.5 - g) / 0.5).clamp(0.0, 1.0)).ceil() as i32);
    if !has_scheduled(s, p, st) { let u = with(&s.d, st, "power", POW[i.clamp(0, 15) as usize]); set_block(s, p, u, 3, REC); schedule(s, p, st, if arrow { 20 } else { 8 }, NORMAL); }
}
/// LightningRodBlock.onLightningStrike.
#[allow(dead_code)]
pub fn lightning_strike(s: &mut Sim, p: P) {
    s.rs.time = s.rs.time.max(s.tick);
    let st = get(s, p);
    if nm(&s.d, st) != "lightning_rod" { return; }
    let u = with(&s.d, st, "powered", "true");
    set_block(s, p, u, 3, REC);
    let me = ty(&s.d, st); update_neighbors_at(s, off(p, opp(facing(&s.d, st))), me);
    schedule(s, p, st, 8, NORMAL);
}
/// LecternBlock.signalPageChange: a 2-tick pulse.
#[allow(dead_code)]
pub fn lectern_page(s: &mut Sim, p: P) {
    s.rs.time = s.rs.time.max(s.tick);
    let st = get(s, p);
    if nm(&s.d, st) != "lectern" { return; }
    set_block(s, p, with(&s.d, st, "powered", "true"), 3, REC);
    let me = ty(&s.d, st); update_neighbors_at(s, off(p, DOWN), me);
    schedule(s, p, st, 2, NORMAL);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tile::{Chunk, Section, Tile, SECS};
    use std::rc::Rc;

    fn world() -> Sim {
        let d = Rc::new(Data::from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/data/data-1.21.1.json")).unwrap());
        let (stone, air) = (d.bid("stone"), d.air);
        let chunks = (0..16).map(|_| Some(Chunk { secs: (0..SECS).map(|i| Section::Uniform(if i < 4 { stone } else { air })).collect() })).collect();
        let tile = Rc::new(Tile { extra: Default::default(), name: "flat".into(), site: [0; 3], cx0: -2, cz0: -2, w: 4, h: 4, chunks });
        let mut s = Sim::new(d, tile, 1);
        s.redstone = true; s.tick = 1000;
        s
    }
    fn spec(d: &Data, sp: &str) -> u16 {
        let (name, props) = match sp.find('[') { Some(i) => (&sp[..i], sp[i + 1..].trim_end_matches(']')), None => (sp, "") };
        props.split(',').filter(|x| !x.is_empty()).fold(d.bid(name), |id, kv| { let mut it = kv.split('='); with(d, id, it.next().unwrap(), it.next().unwrap()) })
    }
    fn place(s: &mut Sim, p: P, sp: &str) { let b = spec(&s.d.clone(), sp); s.set(p[0], p[1], p[2], b); }
    fn name(s: &Sim, p: P) -> String { nm(&s.d, get(s, p)).to_string() }
    fn prop(s: &Sim, p: P, k: &str) -> String { pr(&s.d, get(s, p), k).to_string() }
    fn tick(s: &mut Sim, n: i64) { let mut ev = vec![]; s.advance(n, &mut ev); }
    fn lever(s: &mut Sim, p: P) { place(s, p, "lever[face=floor,facing=north,powered=false]"); }

    /// DoorBlock: a signal at either half opens and powers both at once (setBlock 2 + the shape update of the other half); an update named
    /// with the door's own type is ignored; a click (flags 10) opens both; placed next to power it is placed open.
    #[test]
    fn doors_open_from_either_half_and_ignore_their_own_type() {
        let mut s = world();
        place(&mut s, [0, 0, 0], "oak_door[half=lower,facing=north]");
        place(&mut s, [0, 1, 0], "oak_door[half=upper,facing=north]");
        lever(&mut s, [1, 1, 0]);                                               // beside the upper half
        assert!(crate::redstone::use_block(&mut s, [1, 1, 0]));
        for y in [0, 1] { assert_eq!((prop(&s, [0, y, 0], "open"), prop(&s, [0, y, 0], "powered")), ("true".into(), "true".into()), "half y {}", y); }
        crate::redstone::use_block(&mut s, [1, 1, 0]);
        for y in [0, 1] { assert_eq!(prop(&s, [0, y, 0], "open"), "false"); }
        // the source check: a neighbour update named with oak_door leaves it, one named with stone opens it
        let mut s = world();
        place(&mut s, [0, 0, 0], "oak_door[half=lower,facing=north]");
        place(&mut s, [0, 1, 0], "oak_door[half=upper,facing=north]");
        s.edits.insert((1, 0, 0), s.d.bid("redstone_block"));                    // power without an update
        let st = get(&s, [0, 0, 0]);
        let src = s.d.bid("oak_door"); neighbor_changed(&mut s, [0, 0, 0], st, src);
        assert_eq!(prop(&s, [0, 0, 0], "open"), "false");
        let src = s.d.bid("stone"); neighbor_changed(&mut s, [0, 0, 0], st, src);
        assert_eq!((prop(&s, [0, 0, 0], "open"), prop(&s, [0, 1, 0], "open")), ("true".into(), "true".into()));
        // a click closes both (the power stays: POWERED true, OPEN false)
        assert!(crate::redstone::use_block(&mut s, [0, 1, 0]));
        assert_eq!((prop(&s, [0, 0, 0], "open"), prop(&s, [0, 0, 0], "powered")), ("false".into(), "true".into()));
        // iron doors do not open by hand; a door placed beside power is placed open
        let mut s = world();
        place(&mut s, [3, 0, 0], "redstone_block");
        place(&mut s, [2, 0, 0], "iron_door[half=lower,facing=north]");
        place(&mut s, [2, 1, 0], "iron_door[half=upper,facing=north]");
        assert_eq!((prop(&s, [2, 0, 0], "open"), prop(&s, [2, 1, 0], "open")), ("true".into(), "true".into()));
        assert!(!crate::redstone::use_block(&mut s, [2, 0, 0]));
        // breaking the floor drops the lower half and the upper with it
        s.set(2, -1, 0, s.d.air);
        assert_eq!((name(&s, [2, 0, 0]), name(&s, [2, 1, 0])), ("air".into(), "air".into()));
    }
    /// TrapDoorBlock and FenceGateBlock: OPEN follows POWERED on each change, flags 2; a click toggles only OPEN.
    #[test]
    fn trapdoors_and_fence_gates_follow_their_signal() {
        let mut s = world();
        place(&mut s, [0, 0, 0], "oak_trapdoor[facing=north,half=bottom]");
        place(&mut s, [2, 0, 0], "oak_fence_gate[facing=north]");
        lever(&mut s, [1, 0, 0]);
        crate::redstone::use_block(&mut s, [1, 0, 0]);
        for p in [[0, 0, 0], [2, 0, 0]] { assert_eq!((prop(&s, p, "open"), prop(&s, p, "powered")), ("true".into(), "true".into())); }
        assert!(crate::redstone::use_block(&mut s, [0, 0, 0]));
        assert_eq!((prop(&s, [0, 0, 0], "open"), prop(&s, [0, 0, 0], "powered")), ("false".into(), "true".into()));
        crate::redstone::use_block(&mut s, [1, 0, 0]);
        for p in [[0, 0, 0], [2, 0, 0]] { assert_eq!((prop(&s, p, "open"), prop(&s, p, "powered")), ("false".into(), "false".into())); }
        // a gate opened by a player facing it from the far side turns round
        assert!(crate::redstone::use_block_facing(&mut s, [2, 0, 0], Some("south")));
        assert_eq!((prop(&s, [2, 0, 0], "open"), prop(&s, [2, 0, 0], "facing")), ("true".into(), "south".into()));
        // in_wall from a wall on its axis' side
        place(&mut s, [3, 0, 0], "cobblestone_wall");
        assert_eq!(prop(&s, [2, 0, 0], "in_wall"), "true");
    }
    /// PoweredRailBlock: a rail beside the power and the next 8 along the line are powered, the 10th is not; RailState shapes a line east-west
    /// and a corner for plain rails; a rail without a rigid floor drops.
    #[test]
    fn powered_rails_carry_power_eight_rails_and_rails_connect() {
        let mut s = world();
        for x in 0..12 { place(&mut s, [x, 0, 0], "powered_rail"); }
        for x in 0..12 { assert_eq!(prop(&s, [x, 0, 0], "shape"), "east_west", "rail {}", x); }
        place(&mut s, [-1, 0, 0], "redstone_block");
        let on: Vec<bool> = (0..12).map(|x| prop(&s, [x, 0, 0], "powered") == "true").collect();
        assert_eq!(on, (0..12).map(|x| x <= 8).collect::<Vec<_>>());
        s.set(-1, 0, 0, s.d.air);
        assert!((0..12).all(|x| prop(&s, [x, 0, 0], "powered") == "false"));
        // activator rails are their own line: a powered rail does not carry into them
        place(&mut s, [12, 0, 0], "activator_rail");
        place(&mut s, [-1, 0, 0], "redstone_block");
        assert_eq!(prop(&s, [12, 0, 0], "powered"), "false");
        // plain rails: an L makes a corner
        let mut s = world();
        place(&mut s, [0, 0, 5], "rail");
        place(&mut s, [1, 0, 5], "rail");
        place(&mut s, [0, 0, 6], "rail");
        assert_eq!((prop(&s, [0, 0, 5], "shape"), prop(&s, [1, 0, 5], "shape"), prop(&s, [0, 0, 6], "shape")), ("south_east".into(), "east_west".into(), "north_south".into()));
        // a slope: a rail one up at the end
        place(&mut s, [2, 0, 5], "stone");
        place(&mut s, [2, 1, 5], "rail");
        assert_eq!(prop(&s, [1, 0, 5], "shape"), "ascending_east");
        s.set(0, -1, 6, s.d.air);
        assert_eq!(name(&s, [0, 0, 6]), "air");
        assert!(s.rs.out.iter().any(|e| matches!(e, Effect::Drop(p, _) if *p == [0, 0, 6])));
    }
    /// Pressure plates: an entity in TOUCH_AABB presses on entityInside; the plate re-checks 20 ticks (weighted: 10) later and turns off when
    /// nothing is left; stone plates ignore items; weighted plates give ceil(n / max * 15).
    #[test]
    fn pressure_plates_count_entities_on_their_schedule() {
        let mut s = world();
        place(&mut s, [0, 0, 0], "oak_pressure_plate");
        place(&mut s, [2, 0, 0], "stone_pressure_plate");
        place(&mut s, [4, 0, 0], "light_weighted_pressure_plate");
        place(&mut s, [6, 0, 0], "heavy_weighted_pressure_plate");
        place(&mut s, [0, 0, 1], "redstone_wire");
        for x in [0, 2, 4, 6] { for k in 0..3 { crate::fluid::spawn(&mut s, "stone", 1, [x as f64 + 0.3 + 0.1 * k as f64, 0.0, 0.5], [0.0; 3], 10); } }
        for x in [0, 2, 4, 6] { inside_cell(&mut s, [x, 0, 0]); }
        assert_eq!((prop(&s, [0, 0, 0], "powered"), prop(&s, [2, 0, 0], "powered")), ("true".into(), "false".into()));
        assert_eq!((prop(&s, [4, 0, 0], "power"), prop(&s, [6, 0, 0], "power")), ("3".into(), "1".into()));
        assert_eq!(prop(&s, [0, 0, 1], "power"), "15");
        // a player body presses the stone plate
        s.rs.bodies = vec![(1, [2.2, 0.0, 0.2, 2.8, 1.8, 0.8])];
        inside_cell(&mut s, [2, 0, 0]);
        assert_eq!(prop(&s, [2, 0, 0], "powered"), "true");
        // everything leaves: the weighted plates re-check after 10 ticks, the others after 20
        s.rs.bodies.clear(); s.fl.items.clear();
        tick(&mut s, 9);
        assert_eq!(prop(&s, [4, 0, 0], "power"), "3");
        tick(&mut s, 1);
        assert_eq!(prop(&s, [4, 0, 0], "power"), "0");
        tick(&mut s, 9);
        assert_eq!(prop(&s, [0, 0, 0], "powered"), "true");
        tick(&mut s, 1);
        assert_eq!((prop(&s, [0, 0, 0], "powered"), prop(&s, [2, 0, 0], "powered"), prop(&s, [0, 0, 1], "power")), ("false".into(), "false".into(), "0".into()));
    }
    /// TripWireHookBlock.calculateState: two hooks facing each other across string attach; an entity on the string powers both hooks (and the
    /// block one hangs on, strongly); 10 ticks after it leaves they turn off; cutting the string detaches them.
    #[test]
    fn tripwire_hooks_attach_and_fire() {
        let mut s = world();
        for x in [-1, 5] { place(&mut s, [x, 0, 0], "stone"); }
        place(&mut s, [0, 0, 0], "tripwire_hook[facing=east]");
        for x in 1..4 { place(&mut s, [x, 0, 0], "tripwire"); }
        place(&mut s, [4, 0, 0], "tripwire_hook[facing=west]");
        assert_eq!((prop(&s, [0, 0, 0], "attached"), prop(&s, [4, 0, 0], "attached"), prop(&s, [2, 0, 0], "attached")), ("true".into(), "true".into(), "true".into()));
        assert_eq!((prop(&s, [2, 0, 0], "east"), prop(&s, [2, 0, 0], "west")), ("true".into(), "true".into()));
        place(&mut s, [-1, 1, 0], "redstone_lamp");
        s.rs.bodies = vec![(1, [2.2, 0.0, 0.2, 2.8, 1.8, 0.8])];
        inside_cell(&mut s, [2, 0, 0]);
        assert_eq!((prop(&s, [2, 0, 0], "powered"), prop(&s, [0, 0, 0], "powered"), prop(&s, [4, 0, 0], "powered")), ("true".into(), "true".into(), "true".into()));
        assert_eq!(prop(&s, [-1, 1, 0], "lit"), "true", "the hook powers the block it hangs on strongly");
        s.rs.bodies.clear();
        tick(&mut s, 9);
        assert_eq!(prop(&s, [0, 0, 0], "powered"), "true");
        tick(&mut s, 1);
        assert_eq!((prop(&s, [2, 0, 0], "powered"), prop(&s, [0, 0, 0], "powered")), ("false".into(), "false".into()));
        // breaking the string (no shears) fires the hooks first (onRemove passes it on as powered), they detach on their tick 10 later
        s.set(2, 0, 0, s.d.air);
        assert_eq!((prop(&s, [0, 0, 0], "powered"), prop(&s, [4, 0, 0], "powered"), prop(&s, [0, 0, 0], "attached")), ("true".into(), "true".into(), "true".into()));
        tick(&mut s, 10);
        assert_eq!((prop(&s, [0, 0, 0], "attached"), prop(&s, [4, 0, 0], "attached"), prop(&s, [1, 0, 0], "attached"), prop(&s, [0, 0, 0], "powered")), ("false".into(), "false".into(), "false".into(), "false".into()));
    }
    /// DaylightDetectorBlock: at noon in the open 15, at midnight 0 (inverted: 15 - (15 - 11) = 11), under a roof 0; it updates on game
    /// times divisible by 20 only; a click inverts it at once.
    #[test]
    fn daylight_detectors_read_the_sun() {
        assert_eq!((sky_darken(6000), sky_darken(18000), sky_darken(0)), (0, 11, 0));
        let mut s = world();
        place(&mut s, [0, 0, 0], "daylight_detector");
        place(&mut s, [2, 0, 0], "daylight_detector[inverted=true]");
        place(&mut s, [4, 0, 0], "daylight_detector");
        place(&mut s, [4, 5, 0], "stone");
        s.rs.day = 6000; s.rs.sky_darken = 0;
        tick(&mut s, 1);
        while s.rs.time % 20 != 0 { tick(&mut s, 1); }
        assert_eq!((prop(&s, [0, 0, 0], "power"), prop(&s, [2, 0, 0], "power"), prop(&s, [4, 0, 0], "power")), ("15".into(), "0".into(), "0".into()));
        s.rs.day = 18000; s.rs.sky_darken = 11;
        tick(&mut s, 19);
        assert_eq!(prop(&s, [0, 0, 0], "power"), "15", "not before the next multiple of 20");
        tick(&mut s, 1);
        assert_eq!((prop(&s, [0, 0, 0], "power"), prop(&s, [2, 0, 0], "power")), ("0".into(), "11".into()));
        assert!(crate::redstone::use_block(&mut s, [0, 0, 0]));
        assert_eq!(prop(&s, [0, 0, 0], "power"), "11");
    }
    /// NoteBlock: the instrument from the block below (stone: basedrum, planks: bass, glowstone: pling), a head above wins; a rising edge plays
    /// (a block event) only with air above or a head; a click cycles the note.
    #[test]
    fn note_blocks_take_their_instrument_and_play() {
        let mut s = world();
        place(&mut s, [0, 0, 0], "note_block");
        assert_eq!(prop(&s, [0, 0, 0], "instrument"), "basedrum");
        place(&mut s, [2, 0, 0], "oak_planks");
        place(&mut s, [2, 1, 0], "note_block");
        assert_eq!(prop(&s, [2, 1, 0], "instrument"), "bass");
        s.set(2, 0, 0, s.d.bid("glowstone"));
        assert_eq!(prop(&s, [2, 1, 0], "instrument"), "pling");
        place(&mut s, [0, 1, 0], "zombie_head");
        assert_eq!(prop(&s, [0, 0, 0], "instrument"), "zombie");
        let n = s.rs.events_len();
        lever(&mut s, [1, 0, 0]);
        crate::redstone::use_block(&mut s, [1, 0, 0]);
        assert_eq!((prop(&s, [0, 0, 0], "powered"), s.rs.events_len()), ("true".into(), n + 1));
        assert!(crate::redstone::use_block(&mut s, [2, 1, 0]));
        assert_eq!(prop(&s, [2, 1, 0], "note"), "1");
    }
    /// CopperBulbBlock: LIT toggles on each rising edge (no tick), a comparator reads 15 while lit; a bell and a crafter take POWERED /
    /// TRIGGERED, the crafter ticks 4 later; the lightning rod's strike powers it for 8 ticks; the target block's hit for 8 (20 for an arrow).
    #[test]
    fn bulbs_bells_crafters_rods_and_targets() {
        let mut s = world();
        place(&mut s, [0, 0, 0], "copper_bulb");
        lever(&mut s, [1, 0, 0]);
        let lit = |s: &Sim| prop(s, [0, 0, 0], "lit");
        crate::redstone::use_block(&mut s, [1, 0, 0]);
        assert_eq!(lit(&s), "true");
        crate::redstone::use_block(&mut s, [1, 0, 0]);
        assert_eq!(lit(&s), "true");
        crate::redstone::use_block(&mut s, [1, 0, 0]);
        assert_eq!(lit(&s), "false");
        place(&mut s, [0, 0, -1], "comparator[facing=south]");                  // reads the bulb at z 0
        place(&mut s, [0, 0, -2], "redstone_wire");
        crate::redstone::use_block(&mut s, [1, 0, 0]);
        crate::redstone::use_block(&mut s, [1, 0, 0]);
        tick(&mut s, 2);
        assert_eq!((lit(&s), prop(&s, [0, 0, -2], "power")), ("true".into(), "15".into()));
        // bell and crafter
        let mut s = world();
        place(&mut s, [0, 0, 0], "bell[attachment=floor,facing=north]");
        place(&mut s, [2, 0, 0], "crafter");
        lever(&mut s, [1, 0, 0]);
        let n = s.rs.events_len();
        crate::redstone::use_block(&mut s, [1, 0, 0]);
        assert_eq!((prop(&s, [0, 0, 0], "powered"), prop(&s, [2, 0, 0], "triggered"), s.rs.events_len()), ("true".into(), "true".into(), n + 1));
        tick(&mut s, 3);
        assert!(!s.rs.out.contains(&Effect::Craft([2, 0, 0])));
        tick(&mut s, 1);
        assert!(s.rs.out.contains(&Effect::Craft([2, 0, 0])));
        // lightning rod and target
        let mut s = world();
        place(&mut s, [0, 0, 0], "lightning_rod[facing=up]");
        place(&mut s, [3, 0, 0], "target");
        place(&mut s, [4, 0, 0], "redstone_wire");
        lightning_strike(&mut s, [0, 0, 0]);
        target_hit(&mut s, [3, 0, 0], [3.5, 0.5, 0.0], NORTH, false);
        assert_eq!((prop(&s, [0, 0, 0], "powered"), prop(&s, [3, 0, 0], "power"), prop(&s, [4, 0, 0], "power")), ("true".into(), "15".into(), "15".into()));
        assert_eq!(prop(&s, [4, 0, 0], "west"), "side", "wire points into a target");
        tick(&mut s, 7);
        assert_eq!(prop(&s, [3, 0, 0], "power"), "15");
        tick(&mut s, 1);
        assert_eq!((prop(&s, [0, 0, 0], "powered"), prop(&s, [3, 0, 0], "power"), prop(&s, [4, 0, 0], "power")), ("false".into(), "0".into(), "0".into()));
    }
    /// Comparators read the state-based analog blocks: composter level, cauldron levels, a cake with bites, an end portal frame with an eye,
    /// a respawn anchor's charges, a beehive's honey.
    #[test]
    fn comparators_read_state_based_blocks() {
        for (block, want) in [("composter[level=5]", "5"), ("water_cauldron[level=2]", "2"), ("lava_cauldron", "3"), ("cake[bites=3]", "8"),
            ("end_portal_frame[eye=true]", "15"), ("respawn_anchor[charges=2]", "7"), ("beehive[honey_level=4]", "4"), ("cauldron", "0")] {
            let mut s = world();
            place(&mut s, [0, 0, 0], block);
            place(&mut s, [0, 0, 1], "comparator[facing=north]");
            place(&mut s, [0, 0, 2], "redstone_wire");
            tick(&mut s, 2);
            assert_eq!(prop(&s, [0, 0, 2], "power"), want, "{}", block);
        }
    }
    /// ContainerOpenersCounter: a trapped chest's signal is its openers (wire beside it reads 1, then 2); the recheck tick (5 after the first
    /// open, again while open) takes the count the server reports; a barrel opens and shuts.
    #[test]
    fn trapped_chests_signal_their_openers() {
        let mut s = world();
        place(&mut s, [0, 0, 0], "trapped_chest");
        place(&mut s, [1, 0, 0], "redstone_wire");
        place(&mut s, [3, 0, 0], "barrel[facing=up]");
        let n = s.rs.events_len();
        openers(&mut s, [0, 0, 0], true);
        assert_eq!((prop(&s, [1, 0, 0], "power"), s.rs.events_len()), ("1".into(), n + 1));
        openers(&mut s, [0, 0, 0], true);
        assert_eq!(prop(&s, [1, 0, 0], "power"), "2");
        openers(&mut s, [3, 0, 0], true);
        assert_eq!(prop(&s, [3, 0, 0], "open"), "true");
        s.rs.viewers = [([0, 0, 0], 1)].into_iter().collect();
        tick(&mut s, 5);
        assert_eq!((prop(&s, [1, 0, 0], "power"), prop(&s, [3, 0, 0], "open")), ("1".into(), "false".into()));
        openers(&mut s, [0, 0, 0], false);
        assert_eq!(prop(&s, [1, 0, 0], "power"), "0");
    }
}

/// BubbleColumnBlock.canExistIn: a bubble column or a water source.
fn column_fits(d: &Data, st: u16) -> bool { let n = nm(d, st); n == "bubble_column" || (n == "water" && pr(d, st, "level") == "0") }
/// BubbleColumnBlock.updateColumn(level, pos, getBlockState(pos), below): the column's state from the block below (a column keeps its own,
/// soul sand pushes up, magma drags down, anything else is plain water) set (flags 2) here and up through every cell it fits in.
fn bubble_update(s: &mut Sim, p: P, below: u16) {
    let d = s.d.clone();
    if !column_fits(&d, get(s, p)) { return; }
    let cs = match nm(&d, below) {
        "bubble_column" => below,
        "soul_sand" => state(&d, "bubble_column", &[("drag", "false")]),
        "magma_block" => state(&d, "bubble_column", &[("drag", "true")]),
        _ => d.bid("water"),
    };
    set_block(s, p, cs, 2, REC);
    let mut q = off(p, UP);
    while column_fits(&d, get(s, q)) {
        if !set_block(s, q, cs, 2, REC) { return; }
        q = off(q, UP);
    }
}
