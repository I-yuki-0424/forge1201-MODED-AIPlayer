//! Unit DT9 (docs/proposed/fabric-engine/unit-DT9.md): the block entities the server lacked, as vanilla 1.21.1 runs them.
//! - BrewingStandBlockEntity: serverTick (blaze powder fuel 20, brewTime 400, the ingredient kept, doBrew through PotionBrewing's vanilla
//!   mixes with the ingredient's remainder, has_bottle_0..2 set with flags 2 when the bottles change), its Items as a container (containers.rs
//!   Kind::Brewing) with the hopper rules per slot and face (hopper.rs Ck::Brewing), BrewTime and Fuel saved.
//! - CampfireBlockEntity: cookTick (the four slots, cookingProgress up to cookingTime, the campfire recipe's result or the item itself out
//!   through Containers.dropItemStack, BLOCK_CHANGE), cooldownTick (unlit: progress - 2), Items / CookingTimes / CookingTotalTimes saved.
//! - JukeboxBlockEntity + JukeboxSongPlayer: setTheItem (has_record with flags 2, BLOCK_CHANGE, play / stop with the neighbours updated and
//!   setChanged), tick (the song ends at its length + 20 ticks; every 20 ticks JUKEBOX_PLAY and the note particles' Level.random.nextInt(4)),
//!   the comparator output of the song, signal 15 while playing (Rs.playing), a ContainerSingleItem for hoppers and droppers (Ck::Juke),
//!   RecordItem and ticks_since_song_started saved.
//! - LecternBlockEntity: Book and Page (loadAdditional, setBook), getRedstoneSignal, clearContent's resetBookState.
//! - ComposterBlock.getContainer (WorldlyContainerHolder): InputContainer (UP, compostables, setChanged -> addItem with the chance drawn from
//!   Level.random), OutputContainer (DOWN, bone meal, setChanged -> empty), EmptyContainer at level 7 (Ck::Compost in hopper.rs).
//! - The saved keys of beehives (bees, flower_pos), campfires, signs and hanging signs (front_text, back_text, is_waxed), sculk sensors and
//!   calibrated sculk sensors (last_vibration_frequency, listener: VibrationSystem.Data's event, selector and event_delay).
//! Not modelled: block entities of a loaded world (their tags stay as they were saved), a player's use of these blocks (placeFood, inserting a
//! disc by hand, page turns), a jukebox's canTakeItem (the hopper needs an empty slot), a source entity's UUID in a vibration.
use super::items::{Item, Nbt, Slot};
use super::mob::boss::vibration::{Data as VData, Ge, Info};
use super::Server;
use crate::nbt::{comp, N};
use std::collections::HashMap;

type P = [i32; 3];

/// The state of these block entities by cell.
#[derive(Default)]
pub struct Store {
    pub brew: HashMap<P, Brew>, pub camp: HashMap<P, Camp>, pub juke: HashMap<P, Juke>, pub lect: HashMap<P, Lect>,
    /// ComposterBlock.InputContainer's item between its setItem and its setChanged.
    pub compost_in: Option<(P, Item)>,
}
/// BrewingStandBlockEntity: brewTime, fuel, ingredient, lastPotionCount (null at first).
#[derive(Clone, Default, Debug)]
pub struct Brew { pub time: i32, pub fuel: i32, pub ingredient: String, pub last: Option<[bool; 3]> }
/// CampfireBlockEntity: items, cookingProgress, cookingTime.
#[derive(Clone, Default, Debug)]
pub struct Camp { pub items: [Slot; 4], pub prog: [i32; 4], pub total: [i32; 4] }
/// JukeboxBlockEntity: the item, JukeboxSongPlayer's song (length in ticks, comparator output) and ticksSinceSongStarted; the comparator
/// reading as last told (setChanged).
#[derive(Clone, Default, Debug)]
pub struct Juke { pub item: Slot, pub song: Option<(i64, i32)>, pub ticks: i64, pub sig: i32 }
/// LecternBlockEntity: book, page, pageCount; the reading as last told.
#[derive(Clone, Default, Debug)]
pub struct Lect { pub book: Slot, pub page: i32, pub count: i32, pub sig: i32 }

/// JukeboxSongs.bootstrap: song, length in seconds, comparator output.
const SONGS: &[(&str, i64, i32)] = &[("13", 178, 1), ("cat", 185, 2), ("blocks", 345, 3), ("chirp", 185, 4), ("far", 174, 5), ("mall", 197, 6), ("mellohi", 96, 7),
    ("stal", 150, 8), ("strad", 188, 9), ("ward", 251, 10), ("11", 71, 11), ("wait", 238, 12), ("pigstep", 149, 13), ("otherside", 195, 14), ("5", 178, 15),
    ("relic", 218, 14), ("precipice", 299, 13), ("creator", 176, 12), ("creator_music_box", 73, 11)];
/// JukeboxSong.fromStack of a music disc (its default jukebox_playable): lengthInTicks (Mth.ceil(seconds * 20)) and the comparator output.
pub fn song_of(it: &Item) -> Option<(i64, i32)> { let s = it.id.strip_prefix("music_disc_")?; SONGS.iter().find(|x| x.0 == s).map(|x| (x.1 * 20, x.2)) }

/// PotionBrewing.addVanillaMixes' potion mixes in order (addStartMix: water -> mundane, awkward -> the potion): from, ingredient, to.
const MIXES: &[(&str, &str, &str)] = &[("water", "glowstone_dust", "thick"), ("water", "redstone", "mundane"), ("water", "nether_wart", "awkward"), ("water", "breeze_rod", "mundane"), ("awkward", "breeze_rod", "wind_charged"), ("water", "slime_block", "mundane"), ("awkward", "slime_block", "oozing"), ("water", "stone", "mundane"), ("awkward", "stone", "infested"), ("water", "cobweb", "mundane"), ("awkward", "cobweb", "weaving"), ("awkward", "golden_carrot", "night_vision"), ("night_vision", "redstone", "long_night_vision"), ("night_vision", "fermented_spider_eye", "invisibility"), ("long_night_vision", "fermented_spider_eye", "long_invisibility"), ("invisibility", "redstone", "long_invisibility"), ("water", "magma_cream", "mundane"), ("awkward", "magma_cream", "fire_resistance"), ("fire_resistance", "redstone", "long_fire_resistance"), ("water", "rabbit_foot", "mundane"), ("awkward", "rabbit_foot", "leaping"), ("leaping", "redstone", "long_leaping"), ("leaping", "glowstone_dust", "strong_leaping"), ("leaping", "fermented_spider_eye", "slowness"), ("long_leaping", "fermented_spider_eye", "long_slowness"), ("slowness", "redstone", "long_slowness"), ("slowness", "glowstone_dust", "strong_slowness"), ("awkward", "turtle_helmet", "turtle_master"), ("turtle_master", "redstone", "long_turtle_master"), ("turtle_master", "glowstone_dust", "strong_turtle_master"), ("swiftness", "fermented_spider_eye", "slowness"), ("long_swiftness", "fermented_spider_eye", "long_slowness"), ("water", "sugar", "mundane"), ("awkward", "sugar", "swiftness"), ("swiftness", "redstone", "long_swiftness"), ("swiftness", "glowstone_dust", "strong_swiftness"), ("awkward", "pufferfish", "water_breathing"), ("water_breathing", "redstone", "long_water_breathing"), ("water", "glistering_melon_slice", "mundane"), ("awkward", "glistering_melon_slice", "healing"), ("healing", "glowstone_dust", "strong_healing"), ("healing", "fermented_spider_eye", "harming"), ("strong_healing", "fermented_spider_eye", "strong_harming"), ("harming", "glowstone_dust", "strong_harming"), ("poison", "fermented_spider_eye", "harming"), ("long_poison", "fermented_spider_eye", "harming"), ("strong_poison", "fermented_spider_eye", "strong_harming"), ("water", "spider_eye", "mundane"), ("awkward", "spider_eye", "poison"), ("poison", "redstone", "long_poison"), ("poison", "glowstone_dust", "strong_poison"), ("water", "ghast_tear", "mundane"), ("awkward", "ghast_tear", "regeneration"), ("regeneration", "redstone", "long_regeneration"), ("regeneration", "glowstone_dust", "strong_regeneration"), ("water", "blaze_powder", "mundane"), ("awkward", "blaze_powder", "strength"), ("strength", "redstone", "long_strength"), ("strength", "glowstone_dust", "strong_strength"), ("water", "fermented_spider_eye", "weakness"), ("weakness", "redstone", "long_weakness"), ("awkward", "phantom_membrane", "slow_falling"), ("slow_falling", "redstone", "long_slow_falling")];
/// The container mixes (from, ingredient, to) and the containers.
const CONTAINER_MIXES: &[(&str, &str, &str)] = &[("potion", "gunpowder", "splash_potion"), ("splash_potion", "dragon_breath", "lingering_potion")];
fn is_container(id: &str) -> bool { matches!(id, "potion" | "splash_potion" | "lingering_potion") }
/// The potion of a stack's potion_contents.
pub fn potion_of(it: &Item) -> Option<String> {
    let v = &it.c.extra.iter().find(|e| e.0 == "potion_contents")?.1;
    let t = super::save_ents::snbt(v)?;
    Some(super::items::bare(t.get("potion")?.str()).to_string())
}
/// PotionBrewing.isIngredient.
pub fn is_ingredient(id: &str) -> bool { CONTAINER_MIXES.iter().any(|m| m.1 == id) || MIXES.iter().any(|m| m.1 == id) }
/// PotionBrewing.hasMix(input, ingredient).
pub fn has_mix(input: &Item, ing: &str) -> bool {
    if !is_container(&input.id) { return false; }
    CONTAINER_MIXES.iter().any(|m| m.0 == input.id && m.1 == ing) || potion_of(input).map_or(false, |p| MIXES.iter().any(|m| m.0 == p && m.1 == ing))
}
/// PotionBrewing.mix(ingredient, input).
pub fn mix(ing: &str, input: &Item) -> Item {
    let Some(p) = potion_of(input) else { return input.clone() };
    if let Some(m) = CONTAINER_MIXES.iter().find(|m| m.0 == input.id && m.1 == ing) { return super::mob::potion::stack(m.2, &p); }
    if let Some(m) = MIXES.iter().find(|m| m.0 == p && m.1 == ing) { return super::mob::potion::stack(&input.id, m.2); }
    input.clone()
}
/// BrewingStandBlockEntity.canPlaceItem (canPlaceItemThroughFace asks the same).
pub fn brew_can_place(i: usize, it: &Item, cur: &Slot) -> bool {
    match i { 3 => is_ingredient(&it.id), 4 => it.id == "blaze_powder", _ => matches!(it.id.as_str(), "potion" | "splash_potion" | "lingering_potion" | "glass_bottle") && cur.is_none() }
}
/// ComposterBlock.COMPOSTABLES.
const COMPOSTABLES: &[(&str, f32)] = &[("jungle_leaves", 0.3), ("oak_leaves", 0.3), ("spruce_leaves", 0.3), ("dark_oak_leaves", 0.3), ("acacia_leaves", 0.3), ("cherry_leaves", 0.3), ("birch_leaves", 0.3), ("azalea_leaves", 0.3), ("mangrove_leaves", 0.3), ("oak_sapling", 0.3), ("spruce_sapling", 0.3), ("birch_sapling", 0.3), ("jungle_sapling", 0.3), ("acacia_sapling", 0.3), ("cherry_sapling", 0.3), ("dark_oak_sapling", 0.3), ("mangrove_propagule", 0.3), ("beetroot_seeds", 0.3), ("dried_kelp", 0.3), ("short_grass", 0.3), ("kelp", 0.3), ("melon_seeds", 0.3), ("pumpkin_seeds", 0.3), ("seagrass", 0.3), ("sweet_berries", 0.3), ("glow_berries", 0.3), ("wheat_seeds", 0.3), ("moss_carpet", 0.3), ("pink_petals", 0.3), ("small_dripleaf", 0.3), ("hanging_roots", 0.3), ("mangrove_roots", 0.3), ("torchflower_seeds", 0.3), ("pitcher_pod", 0.3), ("dried_kelp_block", 0.5), ("tall_grass", 0.5), ("flowering_azalea_leaves", 0.5), ("cactus", 0.5), ("sugar_cane", 0.5), ("vine", 0.5), ("nether_sprouts", 0.5), ("weeping_vines", 0.5), ("twisting_vines", 0.5), ("melon_slice", 0.5), ("glow_lichen", 0.5), ("sea_pickle", 0.65), ("lily_pad", 0.65), ("pumpkin", 0.65), ("carved_pumpkin", 0.65), ("melon", 0.65), ("apple", 0.65), ("beetroot", 0.65), ("carrot", 0.65), ("cocoa_beans", 0.65), ("potato", 0.65), ("wheat", 0.65), ("brown_mushroom", 0.65), ("red_mushroom", 0.65), ("mushroom_stem", 0.65), ("crimson_fungus", 0.65), ("warped_fungus", 0.65), ("nether_wart", 0.65), ("crimson_roots", 0.65), ("warped_roots", 0.65), ("shroomlight", 0.65), ("dandelion", 0.65), ("poppy", 0.65), ("blue_orchid", 0.65), ("allium", 0.65), ("azure_bluet", 0.65), ("red_tulip", 0.65), ("orange_tulip", 0.65), ("white_tulip", 0.65), ("pink_tulip", 0.65), ("oxeye_daisy", 0.65), ("cornflower", 0.65), ("lily_of_the_valley", 0.65), ("wither_rose", 0.65), ("fern", 0.65), ("sunflower", 0.65), ("lilac", 0.65), ("rose_bush", 0.65), ("peony", 0.65), ("large_fern", 0.65), ("spore_blossom", 0.65), ("azalea", 0.65), ("moss_block", 0.65), ("big_dripleaf", 0.65), ("hay_block", 0.85), ("brown_mushroom_block", 0.85), ("red_mushroom_block", 0.85), ("nether_wart_block", 0.85), ("warped_wart_block", 0.85), ("flowering_azalea", 0.85), ("bread", 0.85), ("baked_potato", 0.85), ("cookie", 0.85), ("torchflower", 0.85), ("pitcher_plant", 0.85), ("cake", 1.0), ("pumpkin_pie", 1.0), ];
pub fn compost_chance(id: &str) -> Option<f32> { COMPOSTABLES.iter().find(|c| c.0 == id).map(|c| c.1) }
/// CampfireCookingRecipe results (data/minecraft/recipe/*_from_campfire_cooking).
fn campfire_result(id: &str) -> Option<&'static str> {
    Some(match id { "beef" => "cooked_beef", "chicken" => "cooked_chicken", "cod" => "cooked_cod", "kelp" => "dried_kelp", "mutton" => "cooked_mutton",
        "porkchop" => "cooked_porkchop", "potato" => "baked_potato", "rabbit" => "cooked_rabbit", "salmon" => "cooked_salmon", _ => return None })
}
/// The BlockEntityType of the blocks whose keys this unit writes.
fn be_type(n: &str) -> Option<&'static str> {
    Some(match n {
        "beehive" | "bee_nest" => "beehive", "campfire" | "soul_campfire" => "campfire", "sculk_sensor" => "sculk_sensor", "calibrated_sculk_sensor" => "calibrated_sculk_sensor",
        "lectern" => "lectern", "jukebox" => "jukebox",
        _ if n.ends_with("_hanging_sign") => "hanging_sign",
        _ if n.ends_with("_sign") => "sign",
        _ => return None,
    })
}
/// GameEvent's registry name.
pub fn ge_key(e: Ge) -> String {
    use Ge::*;
    let s = match e {
        Step => "step", Swim => "swim", Flap => "flap", ProjectileLand => "projectile_land", HitGround => "hit_ground", Splash => "splash", ItemInteractFinish => "item_interact_finish",
        ProjectileShoot => "projectile_shoot", InstrumentPlay => "instrument_play", EntityAction => "entity_action", Unequip => "unequip", Equip => "equip", EntityDismount => "entity_dismount",
        EntityInteract => "entity_interact", Shear => "shear", EntityMount => "entity_mount", EntityDamage => "entity_damage", Drink => "drink", Eat => "eat", ContainerClose => "container_close",
        BlockClose => "block_close", BlockDeactivate => "block_deactivate", ContainerOpen => "container_open", BlockOpen => "block_open", BlockActivate => "block_activate", PrimeFuse => "prime_fuse",
        NoteBlockPlay => "note_block_play", BlockChange => "block_change", BlockDestroy => "block_destroy", FluidPickup => "fluid_pickup", BlockPlace => "block_place", FluidPlace => "fluid_place",
        EntityPlace => "entity_place", LightningStrike => "lightning_strike", Teleport => "teleport", EntityDie => "entity_die", Explode => "explode", BlockAttach => "block_attach",
        BlockDetach => "block_detach", Resonate(i) => return format!("minecraft:resonate_{}", i), Shriek => "shriek", TendrilsClicking => "sculk_sensor_tendrils_clicking",
        JukeboxPlay => "jukebox_play", JukeboxStopPlay => "jukebox_stop_play",
    };
    format!("minecraft:{}", s)
}
/// VibrationInfo.CODEC (the source's and owner's UUIDs left out: not modelled).
fn vib_info(i: &Info) -> N { comp(vec![("game_event", N::Str(ge_key(i.ev))), ("distance", N::Float(i.distance)), ("pos", N::List(i.pos.iter().map(|x| N::Double(*x)).collect()))]) }
/// VibrationSystem.Data.CODEC: event (the vibration in travel), selector (the candidate and its tick, -1 when none), event_delay.
pub fn listener_tag(d: Option<&VData>) -> N {
    let dd = VData::default();
    let d = d.unwrap_or(&dd);
    let mut sel = vec![];
    if let Some((i, _)) = &d.candidate { sel.push(("event", vib_info(i))); }
    sel.push(("tick", N::Long(d.candidate.as_ref().map_or(-1, |c| c.1))));
    let mut v = vec![];
    if let Some(i) = &d.current { v.push(("event", vib_info(i))); }
    v.push(("selector", comp(sel))); v.push(("event_delay", N::Int(d.travel)));
    comp(v)
}
/// SignText's default (four empty lines, black, not glowing).
fn sign_text() -> N {
    comp(vec![("messages", N::List((0..4).map(|_| N::Str("\"\"".into())).collect())), ("color", N::Str("black".into())), ("has_glowing_text", N::Byte(0))])
}
/// ContainerHelper.saveAllItems of a fixed array (empty slots left out, the list always written).
fn items_tag(v: &[Slot]) -> N { super::save_ents::items_list(v) }
/// The pages of a book stack (WrittenBookContent / WritableBookContent): LecternBlockEntity.getPageCount.
fn page_count(it: &Slot) -> i32 {
    let Some(it) = it else { return 0 };
    it.c.extra.iter().find(|e| e.0 == "writable_book_content" || e.0 == "written_book_content").and_then(|e| super::save_ents::snbt(&e.1)).map_or(0, |t| t.get("pages").map_or(0, |p| p.list().len() as i32))
}
fn int_array(t: &Nbt, k: &str) -> Option<Vec<i32>> { if let Some(Nbt::List(l)) = t.get(k) { Some(l.iter().map(|x| x.num() as i32).collect()) } else { None } }

impl Server {
    fn center(c: P) -> [f64; 3] { [c[0] as f64 + 0.5, c[1] as f64 + 0.5, c[2] as f64 + 0.5] }
    fn state_with(&self, c: P, k: &str, v: &str) -> Option<u16> { let b = self.s.blk(c[0], c[1], c[2])?; Some(crate::redstone::with(&self.d, b, k, v)) }
    fn st(&self, c: P) -> u16 { self.s.blk(c[0], c[1], c[2]).unwrap_or(self.d.air) }

    // ---- loading (BlockInput.place's loadWithComponents, data merge) ----
    /// loadAdditional of this unit's block entities from a block tag (setblock / fill) or a merged tag (data merge: the keys absent keep their
    /// value, as the merged tag holds them). True when the block is one of them (no container Items to load).
    pub(super) fn dt9_load(&mut self, c: P, t: &Nbt) -> bool {
        let r = self.dt9_load_tag(c, t);
        // the comparators read the loaded block entity from now on (no setChanged: the command's blockUpdated reaches them)
        if r { let v = self.dt9_live_signal(c); if let Some(j) = self.dt9.juke.get_mut(&c) { j.sig = v; } if let Some(l) = self.dt9.lect.get_mut(&c) { l.sig = v; } self.container_silent(c); }
        r
    }
    fn dt9_load_tag(&mut self, c: P, t: &Nbt) -> bool {
        let d = self.d.clone();
        let item = |x: Option<&Nbt>| x.and_then(|x| Item::from_nbt(x, &d));
        match self.name_at(c).as_str() {
            "brewing_stand" => {
                let b = self.dt9.brew.entry(c).or_default();
                if let Some(x) = t.get("BrewTime") { b.time = x.num() as i16 as i32; }
                if let Some(x) = t.get("Fuel") { b.fuel = x.num() as i8 as i32; }
                false
            }
            // HopperBlockEntity.loadAdditional: cooldownTime = TransferCooldown (absent: 0)
            "hopper" => { self.hop.entry(c).or_default().cooldown = t.get("TransferCooldown").map_or(0, |x| x.num() as i32); false }
            "campfire" | "soul_campfire" => {
                let k = self.dt9.camp.entry(c).or_default();
                if let Some(Nbt::List(l)) = t.get("Items") { k.items = Default::default(); for e in l { if let (Some(s), Some(it)) = (e.get("Slot"), item(Some(e))) { if let Some(x) = k.items.get_mut(s.num() as usize) { *x = Some(it); } } } }
                if let Some(v) = int_array(t, "CookingTimes") { for (i, x) in v.into_iter().take(4).enumerate() { k.prog[i] = x; } }
                if let Some(v) = int_array(t, "CookingTotalTimes") { for (i, x) in v.into_iter().take(4).enumerate() { k.total[i] = x; } }
                true
            }
            "jukebox" => {
                let j = self.dt9.juke.entry(c).or_default();
                if t.get("RecordItem").is_some() { j.item = item(t.get("RecordItem")); }
                // ticks_since_song_started: setSongWithoutPlaying unless the song has finished
                if let (Some(x), Some(s)) = (t.get("ticks_since_song_started"), j.item.as_ref().and_then(song_of)) { let l = x.num() as i64; if l < s.0 + 20 { j.song = Some(s); j.ticks = l; } }
                let on = j.song.is_some();
                if on { self.s.rs.playing.insert(c, 15); } else { self.s.rs.playing.remove(&c); }
                true
            }
            "lectern" => {
                let l = self.dt9.lect.entry(c).or_default();
                if t.get("Book").is_some() { l.book = item(t.get("Book")); }
                l.count = page_count(&l.book);
                let p = t.get("Page").map_or(l.page, |x| x.num() as i32);
                l.page = p.max(0).min(l.count - 1);
                true
            }
            _ => false,
        }
    }
    /// data merge block on a block entity of this unit that is no container: the merged tag loaded, setChanged. None when not one of them.
    pub(super) fn dt9_merge(&mut self, c: P, t: &Nbt) -> Option<String> {
        if !matches!(self.name_at(c).as_str(), "campfire" | "soul_campfire" | "jukebox" | "lectern") { return None; }
        self.dt9_load(c, t);
        self.be_changed(c);
        Some(format!("Modified block data of {}, {}, {}", c[0], c[1], c[2]))
    }
    /// BlockEntity.setChanged of a jukebox or lectern: the reading brought up to date (the comparators read it from now on), then
    /// updateNeighbourForOutputSignal.
    pub(super) fn be_changed(&mut self, c: P) {
        let v = self.dt9_live_signal(c);
        if let Some(j) = self.dt9.juke.get_mut(&c) { j.sig = v; }
        if let Some(l) = self.dt9.lect.get_mut(&c) { l.sig = v; }
        self.container_touched(c);
    }
    fn dt9_live_signal(&self, c: P) -> i32 {
        match self.name_at(c).as_str() {
            "jukebox" => self.dt9.juke.get(&c).and_then(|j| j.item.as_ref().and_then(song_of)).map_or(0, |s| s.1),
            // LecternBlock.getAnalogOutputSignal: with a book, getRedstoneSignal
            "lectern" if self.prop_at(c, "has_book") == "true" => self.dt9.lect.get(&c).map_or(0, |l| {
                let f = if l.count > 1 { l.page as f32 / (l.count as f32 - 1.0) } else { 1.0 };
                (f * 14.0).floor() as i32 + l.book.is_some() as i32
            }),
            _ => 0,
        }
    }
    /// The comparator reading of a jukebox or lectern (as last told by setChanged). None for other blocks.
    pub(super) fn dt9_signal(&self, c: P) -> Option<i32> {
        match self.name_at(c).as_str() { "jukebox" => Some(self.dt9.juke.get(&c).map_or(0, |j| j.sig)), "lectern" => Some(self.dt9.lect.get(&c).map_or(0, |l| l.sig)), _ => None }
    }
    /// Clearable.tryClear (SetBlockCommand, FillCommand) of this unit's block entities: the campfire's items, the jukebox's record
    /// (setTheItem(EMPTY): has_record off, the song stopped), the lectern's book (setBook(EMPTY): resetBookState). The brewing stand's Items go
    /// with the containers'.
    pub(super) fn dt9_clear(&mut self, c: P) {
        if let Some(k) = self.dt9.camp.get_mut(&c) { k.items = Default::default(); }
        if self.dt9.juke.get(&c).map_or(false, |j| j.item.is_some() || j.song.is_some()) { self.juke_set(c, None); }
        if self.dt9.lect.get(&c).map_or(false, |l| l.book.is_some()) {
            if let Some(l) = self.dt9.lect.get_mut(&c) { l.book = None; l.page = 0; l.count = 0; }
            if self.name_at(c) == "lectern" {
                // LecternBlock.resetBookState: POWERED off, HAS_BOOK off (flags 3), BLOCK_CHANGE, the block below updated
                if let Some(st) = self.state_with(c, "powered", "false").map(|s| crate::redstone::with(&self.d, s, "has_book", "false")) {
                    crate::redstone::level_set(&mut self.s, c, st, 3);
                    self.game_event(Ge::BlockChange, Self::center(c), None, Some(st));
                    crate::redstone::update_neighbors(&mut self.s, [c[0], c[1] - 1, c[2]]);
                }
            }
            self.be_changed(c);
        }
    }

    // ---- ticking (Level.tickBlockEntities) ----
    /// BrewingStandBlockEntity.serverTick.
    pub(super) fn brew_tick(&mut self, c: P) {
        let mut v = self.bes.get(&c).cloned().unwrap_or_else(|| vec![None; 5]);
        if v.len() != 5 { return; }
        let mut b = self.dt9.brew.get(&c).cloned().unwrap_or_default();
        let st = self.st(c);
        if b.fuel <= 0 && v[4].as_ref().map_or(false, |i| i.id == "blaze_powder") {
            b.fuel = 20;
            if let Some(x) = v[4].as_mut() { x.n -= 1; if x.n == 0 { v[4] = None; } }
            self.bes.insert(c, v.clone()); self.dt9.brew.insert(c, b.clone());
            self.container_touched(c);
        }
        // isBrewable: an ingredient and a bottle it mixes with
        let brewable = v[3].as_ref().map_or(false, |g| is_ingredient(&g.id) && (0..3).any(|i| v[i].as_ref().map_or(false, |x| has_mix(x, &g.id))));
        if b.time > 0 {
            b.time -= 1;
            if b.time == 0 && brewable {
                // doBrew: each bottle mixed, the ingredient shrunk (its remainder in its place or dropped), level event 1035
                if let Some(g) = v[3].clone() {
                    for i in 0..3 { if let Some(x) = v[i].clone() { v[i] = Some(mix(&g.id, &x)); } }
                    let mut g2 = g.clone(); g2.n -= 1;
                    let rem = if g.id == "dragon_breath" { Some("glass_bottle") } else { None };
                    v[3] = if g2.n > 0 { Some(g2) } else { None };
                    if let Some(r) = rem {
                        if v[3].is_none() { v[3] = Some(Item::new(r, 1)); }
                        else { let at = [c[0] as f64, c[1] as f64, c[2] as f64]; for (id, n) in crate::fluid::drop_item_stack(&mut self.s, at, r, 1) { self.keep(id, Item::new(r, n)); } }
                    }
                }
            } else if !brewable || v[3].as_ref().map_or(true, |g| g.id != b.ingredient) { b.time = 0; }
            self.bes.insert(c, v.clone()); self.dt9.brew.insert(c, b.clone());
            self.container_touched(c);
        } else if brewable && b.fuel > 0 {
            b.fuel -= 1; b.time = 400;
            b.ingredient = v[3].as_ref().map_or(String::new(), |g| g.id.clone());
            self.dt9.brew.insert(c, b.clone());
            self.container_touched(c);
        }
        let bits = [v[0].is_some(), v[1].is_some(), v[2].is_some()];
        if b.last != Some(bits) {
            b.last = Some(bits);
            self.dt9.brew.insert(c, b);
            if self.d.block(st).name != "brewing_stand" { return; }
            let mut s2 = st;
            for (i, on) in bits.iter().enumerate() { s2 = crate::redstone::with(&self.d, s2, &format!("has_bottle_{}", i), if *on { "true" } else { "false" }); }
            crate::redstone::level_set(&mut self.s, c, s2, 2);
        } else { self.dt9.brew.insert(c, b); }
    }
    /// CampfireBlockEntity.cookTick (lit) / cooldownTick (unlit).
    pub(super) fn campfire_tick(&mut self, c: P) {
        let Some(mut k) = self.dt9.camp.get(&c).cloned() else { return };
        let st = self.st(c);
        let mut any = false;
        if self.prop_at(c, "lit") == "true" {
            for i in 0..4 {
                let Some(it) = k.items[i].clone() else { continue };
                any = true;
                k.prog[i] += 1;
                if k.prog[i] >= k.total[i] {
                    let out = campfire_result(&it.id).map_or(it.clone(), |r| Item::new(r, 1));
                    let at = [c[0] as f64, c[1] as f64, c[2] as f64];
                    for (id, n) in crate::fluid::drop_item_stack(&mut self.s, at, &out.id, out.n) { self.keep(id, out.with(n)); }
                    k.items[i] = None;
                    self.dt9.camp.insert(c, k.clone());
                    self.game_event(Ge::BlockChange, Self::center(c), None, Some(st));
                }
            }
        } else {
            for i in 0..4 { if k.prog[i] > 0 { any = true; k.prog[i] = (k.prog[i] - 2).clamp(0, k.total[i].max(0)); } }
        }
        self.dt9.camp.insert(c, k);
        if any { crate::redstone::container_changed(&mut self.s, c); }
    }
    /// JukeboxBlockEntity.tick -> JukeboxSongPlayer.tick.
    pub(super) fn jukebox_tick(&mut self, c: P) {
        let Some(j) = self.dt9.juke.get(&c) else { return };
        let Some((len, _)) = j.song else { return };
        if j.ticks >= len + 20 { self.juke_stop(c); return; }
        if j.ticks % 20 == 0 {
            let st = self.st(c);
            self.game_event(Ge::JukeboxPlay, Self::center(c), None, Some(st));
            self.s.rt.random.next_int_b(4);                                     // spawnMusicParticles: Level.random.nextInt(4) / 24
        }
        if let Some(j) = self.dt9.juke.get_mut(&c) { j.ticks += 1; }
    }
    /// JukeboxBlockEntity.setTheItem.
    pub(super) fn juke_set(&mut self, c: P, it: Slot) {
        let song = it.as_ref().and_then(song_of);
        let has = it.is_some();
        self.dt9.juke.entry(c).or_default().item = it;
        // notifyItemChangedInJukebox: the block still the block entity's: HAS_RECORD with flags 2, BLOCK_CHANGE
        if self.name_at(c) == "jukebox" {
            let st = self.st(c);
            if let Some(s2) = self.state_with(c, "has_record", if has { "true" } else { "false" }) { crate::redstone::level_set(&mut self.s, c, s2, 2); }
            self.game_event(Ge::BlockChange, Self::center(c), None, Some(st));
        }
        match song {
            Some(s) if has => {
                // JukeboxSongPlayer.play: level event 1010, onSongChanged
                if let Some(j) = self.dt9.juke.get_mut(&c) { j.song = Some(s); j.ticks = 0; }
                self.s.rs.playing.insert(c, 15);
                self.song_changed(c);
            }
            _ => self.juke_stop(c),
        }
    }
    /// JukeboxSongPlayer.stop: JUKEBOX_STOP_PLAY, level event 1011, onSongChanged.
    fn juke_stop(&mut self, c: P) {
        if self.dt9.juke.get(&c).map_or(true, |j| j.song.is_none()) { return; }
        if let Some(j) = self.dt9.juke.get_mut(&c) { j.song = None; j.ticks = 0; }
        self.s.rs.playing.remove(&c);
        let st = self.st(c);
        self.game_event(Ge::JukeboxStopPlay, Self::center(c), None, Some(st));
        self.song_changed(c);
    }
    /// JukeboxBlockEntity.onSongChanged: updateNeighborsAt, setChanged.
    fn song_changed(&mut self, c: P) { crate::redstone::update_neighbors(&mut self.s, c); self.be_changed(c); }

    // ---- ComposterBlock's containers (hopper.rs) ----
    /// ComposterBlock.InputContainer.setChanged / OutputContainer.setChanged.
    pub(super) fn compost_changed(&mut self, c: P) {
        let lv: i32 = self.prop_at(c, "level").parse().unwrap_or(0);
        if lv == 8 { self.compost_empty(c); return; }
        let Some((p, it)) = self.dt9.compost_in.take() else { return };
        if p != c { return; }
        self.compost_add(c, &it.id);
    }
    /// ComposterBlock.addItem: a level 0 composter always takes a compostable, else Level.random.nextDouble() < chance; the new level with flags
    /// 3, BLOCK_CHANGE, at 7 the 20-tick block tick.
    pub(super) fn compost_add(&mut self, c: P, id: &str) -> bool {
        let lv: i32 = self.prop_at(c, "level").parse().unwrap_or(0);
        let f = compost_chance(id).unwrap_or(-1.0);
        if (lv != 0 || !(f > 0.0)) && !(self.s.rt.random.next_double() < f as f64) { return false; }
        let Some(s2) = self.state_with(c, "level", &(lv + 1).to_string()) else { return false };
        crate::redstone::level_set(&mut self.s, c, s2, 3);
        self.game_event(Ge::BlockChange, Self::center(c), None, Some(s2));
        if lv + 1 == 7 { crate::redstone::schedule_block(&mut self.s, c, s2, 20); }
        true
    }
    /// ComposterBlock.empty: level 0 with flags 3, BLOCK_CHANGE.
    fn compost_empty(&mut self, c: P) {
        let Some(s2) = self.state_with(c, "level", "0") else { return };
        crate::redstone::level_set(&mut self.s, c, s2, 3);
        self.game_event(Ge::BlockChange, Self::center(c), None, Some(s2));
    }

    // ---- saving (BlockEntity.saveAdditional) ----
    /// BrewingStandBlockEntity.saveAdditional's own keys.
    pub(super) fn brew_keys(&self, p: P, e: &mut N) {
        let b = self.dt9.brew.get(&p).cloned().unwrap_or_default();
        e.put("BrewTime", N::Short(b.time as i16)); e.put("Fuel", N::Byte(b.fuel as i8));
    }
    /// The tags of this unit's block entities in a chunk's block-entity cells (not where a stored or generated tag is).
    pub(super) fn dt9_save(&self, cells: &[P], skip: &[P], stored: &mut Vec<N>) {
        for &p in cells {
            let name = self.name_at(p);
            let Some(ty) = be_type(&name) else { continue };
            if skip.contains(&p) || stored.iter().any(|e| e.get("x").map(|v| v.int() as i32) == Some(p[0]) && e.get("y").map(|v| v.int() as i32) == Some(p[1]) && e.get("z").map(|v| v.int() as i32) == Some(p[2])) { continue; }
            let mut e = comp(vec![("id", N::Str(format!("minecraft:{}", ty))), ("x", N::Int(p[0])), ("y", N::Int(p[1])), ("z", N::Int(p[2]))]);
            match ty {
                "beehive" => {
                    let h = self.ents.pet.hives.get(&p);
                    let bees: Vec<N> = h.map_or(vec![], |h| h.stored.iter().map(|(m, t, mt)| {
                        let mut d = self.mob_tag(m);
                        for k in ["Air", "ArmorDropChances", "ArmorItems", "Brain", "CanPickUpLoot", "DeathTime", "FallDistance", "FallFlying", "Fire", "HandDropChances", "HandItems",
                            "HurtByTimestamp", "HurtTime", "LeftHanded", "Motion", "NoGravity", "OnGround", "PortalCooldown", "Pos", "Rotation", "SleepingX", "SleepingY", "SleepingZ",
                            "CannotEnterHiveTicks", "TicksSincePollination", "CropsGrownSincePollination", "hive_pos", "Passengers", "leash", "UUID"] { d.remove(k); }
                        comp(vec![("entity_data", d), ("ticks_in_hive", N::Int(*t)), ("min_ticks_in_hive", N::Int(*mt))])
                    }).collect());
                    e.put("bees", N::List(bees));
                    if let Some(f) = h.and_then(|h| h.flower) { e.put("flower_pos", N::Ints(f.to_vec())); }
                }
                "campfire" => {
                    let k = self.dt9.camp.get(&p).cloned().unwrap_or_default();
                    e.put("Items", items_tag(&k.items)); e.put("CookingTimes", N::Ints(k.prog.to_vec())); e.put("CookingTotalTimes", N::Ints(k.total.to_vec()));
                }
                "sign" | "hanging_sign" => { e.put("front_text", sign_text()); e.put("back_text", sign_text()); e.put("is_waxed", N::Byte(0)); }
                "sculk_sensor" | "calibrated_sculk_sensor" => {
                    e.put("last_vibration_frequency", N::Int(self.s.rs.sculk_freq.get(&p).copied().unwrap_or(0)));
                    e.put("listener", listener_tag(self.ents.boss.vib.sensors.get(&p)));
                }
                "jukebox" => if let Some(j) = self.dt9.juke.get(&p) {
                    if let Some(it) = &j.item { e.put("RecordItem", super::save_ents::item_tag(it)); }
                    if j.song.is_some() { e.put("ticks_since_song_started", N::Long(j.ticks)); }
                },
                "lectern" => if let Some(l) = self.dt9.lect.get(&p) { if let Some(b) = &l.book { e.put("Book", super::save_ents::item_tag(b)); e.put("Page", N::Int(l.page)); } },
                _ => {}
            }
            stored.push(e);
        }
    }
}

/// WritableBookContent.CODEC of a parsed component: pages as Filterable<String> ({raw: ...}; a bare string is its raw text).
pub fn writable_snbt(v: &Nbt) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let pages: Vec<String> = match v.get("pages") {
        Some(Nbt::List(l)) => l.iter().filter_map(|p| match p {
            Nbt::Str(s) => Some(format!("{{raw:\"{}\"}}", esc(s))),
            Nbt::Comp(_) => { let raw = p.get("raw")?.str()?; Some(match p.get("filtered").and_then(|f| f.str()) { Some(f) => format!("{{raw:\"{}\",filtered:\"{}\"}}", esc(raw), esc(f)), None => format!("{{raw:\"{}\"}}", esc(raw)) }) }
            _ => None,
        }).collect(),
        _ => vec![],
    };
    format!("{{pages:[{}]}}", pages.join(","))
}
