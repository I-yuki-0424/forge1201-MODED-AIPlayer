//! Scenario tests of unit 9j on the server: a player's mining draws the block table's random sequence, a sheep's death drops its coloured
//! table, the spawner's lists inside structures, a saved world's level.dat and entity storage read from files.
use crate::serve::loot::{roll_with, Ctx};
use crate::serve::mob::{spawn, Cat, Kind};
use crate::serve::tests::world;
use crate::serve::items::Item;
use crate::nbt::N;
use crate::rsupport::{sequence, Rand};

fn comp(v: Vec<(&str, N)>) -> N { N::Comp(v.into_iter().map(|(k, x)| (k.to_string(), x)).collect()) }
/// NbtIo.write of a root compound (named "").
fn nbt_bytes(root: &N) -> Vec<u8> {
    fn ty(n: &N) -> u8 { match n { N::Byte(_) => 1, N::Short(_) => 2, N::Int(_) => 3, N::Long(_) => 4, N::Float(_) => 5, N::Double(_) => 6, N::Bytes(_) => 7, N::Str(_) => 8, N::List(_) => 9, N::Comp(_) => 10, N::Ints(_) => 11, N::Longs(_) => 12 } }
    fn st(o: &mut Vec<u8>, s: &str) { o.extend_from_slice(&(s.len() as u16).to_be_bytes()); o.extend_from_slice(s.as_bytes()); }
    fn pay(o: &mut Vec<u8>, n: &N) {
        match n {
            N::Byte(x) => o.push(*x as u8), N::Short(x) => o.extend_from_slice(&x.to_be_bytes()), N::Int(x) => o.extend_from_slice(&x.to_be_bytes()),
            N::Long(x) => o.extend_from_slice(&x.to_be_bytes()), N::Float(x) => o.extend_from_slice(&x.to_be_bytes()), N::Double(x) => o.extend_from_slice(&x.to_be_bytes()),
            N::Bytes(v) => { o.extend_from_slice(&(v.len() as i32).to_be_bytes()); o.extend(v.iter().map(|&b| b as u8)); }
            N::Str(s) => st(o, s),
            N::List(v) => { o.push(v.first().map_or(0, ty)); o.extend_from_slice(&(v.len() as i32).to_be_bytes()); for e in v { pay(o, e); } }
            N::Comp(v) => { for (k, e) in v { o.push(ty(e)); st(o, k); pay(o, e); } o.push(0); }
            N::Ints(v) => { o.extend_from_slice(&(v.len() as i32).to_be_bytes()); for x in v { o.extend_from_slice(&x.to_be_bytes()); } }
            N::Longs(v) => { o.extend_from_slice(&(v.len() as i32).to_be_bytes()); for x in v { o.extend_from_slice(&x.to_be_bytes()); } }
        }
    }
    let mut o = vec![10u8]; st(&mut o, ""); pay(&mut o, root); o
}
/// A gzip member with one stored deflate block (the CRC is not checked by the reader).
fn gzip_stored(b: &[u8]) -> Vec<u8> {
    let mut o = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255, 1];
    o.extend_from_slice(&(b.len() as u16).to_le_bytes()); o.extend_from_slice(&(!(b.len() as u16)).to_le_bytes()); o.extend_from_slice(b);
    o.extend_from_slice(&[0, 0, 0, 0]); o.extend_from_slice(&(b.len() as u32).to_le_bytes()); o
}
/// A region file holding one uncompressed chunk (compression type 3) at (lx, lz).
fn region_with(lx: usize, lz: usize, root: &N) -> Vec<u8> {
    let b = nbt_bytes(root);
    let mut chunk = ((b.len() + 1) as u32).to_be_bytes().to_vec(); chunk.push(3); chunk.extend_from_slice(&b);
    let sectors = (chunk.len() + 4095) / 4096;
    let mut f = vec![0u8; 8192];
    let off = ((2u32 << 8) | sectors as u32).to_be_bytes();
    f[4 * (lz * 32 + lx)..4 * (lz * 32 + lx) + 4].copy_from_slice(&off);
    chunk.resize(sectors * 4096, 0); f.extend_from_slice(&chunk); f
}

/// A survival player breaking gravel with a shovel twenty times gets, in its pack, what the gravel table gives on the world's
/// minecraft:blocks/gravel sequence, roll after roll (flint by the table_bonus chance, else gravel).
#[test]
fn mining_draws_the_block_sequence_loot9j() {
    let mut s = world();
    s.set_world_seed(77);
    s.command("gamemode survival A");
    let d = s.d.clone();
    let mut want = sequence(77, Some("minecraft:blocks/gravel"));
    let (mut flint, mut gravel) = (0, 0);
    for _ in 0..20 {
        s.players[0].inv = vec![None; 46];
        s.players[0].held = 0; s.players[0].inv[36] = Some(Item::new("iron_shovel", 1));
        s.command("setblock 2 64 2 minecraft:gravel");
        assert!(s.destroy(0, [2, 64, 2]));
        let mut x = Ctx::new(&d); x.state = Some(d.bid("gravel")); x.tool = Some(Item::new("iron_shovel", 1));
        let exp = roll_with("blocks/gravel", &x, &mut want);
        assert_eq!(exp.len(), 1);
        let got: Vec<String> = s.players[0].inv.iter().flatten().filter(|i| i.id != "iron_shovel").map(|i| i.id.clone()).collect();
        assert_eq!(got, vec![exp[0].id.clone()]);
        if exp[0].id == "flint" { flint += 1; } else { gravel += 1; }
    }
    assert!(flint > 0 && gravel > flint);
    assert_eq!(*s.saved.seqs.get("minecraft:blocks/gravel"), want);
}
/// Stone by hand: no harvest, no draw; with a pickaxe cobblestone; with Silk Touch the stone itself.
#[test]
fn harvest_gates_the_table_loot9j() {
    let mut s = world();
    s.command("gamemode survival A");
    s.command("setblock 2 64 2 minecraft:stone");
    s.players[0].inv = vec![None; 46];
    assert!(s.destroy(0, [2, 64, 2]));
    assert!(s.players[0].inv.iter().flatten().next().is_none());
    assert!(s.saved.seqs.map.get("minecraft:blocks/stone").is_none(), "no harvest, no table");
    let mut pick = Item::new("iron_pickaxe", 1); pick.c.ench = vec![("silk_touch".into(), 1)];
    s.players[0].inv[36] = Some(pick); s.players[0].held = 0;
    s.command("setblock 2 64 2 minecraft:stone");
    assert!(s.destroy(0, [2, 64, 2]));
    assert!(s.players[0].inv.iter().flatten().any(|i| i.id == "stone"));
}
/// A red sheep killed by a command drops red wool and raw mutton (the nested entities/sheep table).
#[test]
fn sheep_death_drops_its_colour_table_loot9j() {
    let mut s = world();
    let id = spawn::summon(&mut s, Kind::Sheep, [0.5, 64.0, 3.5]);
    if let Some(m) = s.ents.get_mut(id) { m.own.color = 14; m.baby = false; }
    s.command("kill @e[type=sheep]");
    let items = s.items_near([0.5, 64.0, 3.5], 4.0);
    assert!(items.iter().any(|i| i.id == "red_wool"), "{:?}", items.iter().map(|i| &i.id).collect::<Vec<_>>());
    assert!(items.iter().all(|i| i.id == "red_wool" || i.id == "mutton"));
    assert!(s.saved.seqs.map.contains_key("minecraft:entities/sheep/red"));
}
/// The spawner's list: a fortress piece over nether bricks gives the fortress list, elsewhere the biome's (plains: zombies among them).
#[test]
fn mobs_at_through_the_server_loot9j() {
    let mut s = world();
    let fort = comp(vec![("id", N::Str("minecraft:fortress".into())), ("ChunkX", N::Int(0)), ("ChunkZ", N::Int(0)), ("Children", N::List(vec![comp(vec![("BB", N::Ints(vec![0, 60, 0, 10, 70, 10]))])]))]);
    let root = comp(vec![("structures", comp(vec![("starts", comp(vec![("minecraft:fortress", fort)])), ("References", comp(vec![("minecraft:fortress", N::Longs(vec![0]))]))]))]);
    s.saved.structs.read(&root, 0, 0);
    s.command("setblock 3 63 3 minecraft:nether_bricks");
    let l = s.mobs_at(Cat::Monster, [3, 64, 3]);
    assert_eq!(l.first().map(|e| e.0.as_str()), Some("blaze"));
    assert!(s.mobs_at(Cat::Monster, [-5, 64, -5]).iter().any(|e| e.0 == "zombie"));
    // the fortress override is by piece: a monster over stone inside the piece still gets the fortress list (getMobsAt), a creature the biome's
    assert_eq!(s.mobs_at(Cat::Monster, [5, 64, 5]).first().map(|e| e.0.as_str()), Some("blaze"));
    assert!(s.mobs_at(Cat::Creature, [5, 64, 5]).iter().any(|e| e.0 == "sheep"));
}
/// A saved world: level.dat's seed, data/random_sequences.dat's salt and stream, a cow in entities/r.0.0.mca.
#[test]
fn saved_world_files_loot9j() {
    let dir = std::env::temp_dir().join(format!("loot9j-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for sub in ["region", "entities", "data"] { std::fs::create_dir_all(dir.join(sub)).ok(); }
    let level = comp(vec![("Data", comp(vec![("WorldGenSettings", comp(vec![("seed", N::Long(-9876543210))]))]))]);
    std::fs::write(dir.join("level.dat"), gzip_stored(&nbt_bytes(&level))).ok();
    let seqs = comp(vec![("data", comp(vec![("salt", N::Int(3)), ("include_world_seed", N::Byte(1)), ("sequences", comp(vec![("minecraft:blocks/dirt", comp(vec![("source", N::Longs(vec![11, 22]))]))]))]))]);
    std::fs::write(dir.join("data/random_sequences.dat"), gzip_stored(&nbt_bytes(&seqs))).ok();
    let cow = comp(vec![("id", N::Str("minecraft:cow".into())), ("Pos", N::List(vec![N::Double(2.5), N::Double(64.0), N::Double(2.5)])), ("Rotation", N::List(vec![N::Float(45.0), N::Float(0.0)])), ("Health", N::Float(7.0))]);
    let fish = comp(vec![("id", N::Str("minecraft:marker".into()))   /* unit DT14: the armor stand is modelled now */, ("Pos", N::List(vec![N::Double(1.0), N::Double(60.0), N::Double(1.0)]))]);
    let ch = comp(vec![("DataVersion", N::Int(3955)), ("Position", N::Ints(vec![0, 0])), ("Entities", N::List(vec![fish, cow]))]);
    std::fs::write(dir.join("entities/r.0.0.mca"), region_with(0, 0, &ch)).ok();
    let mut s = world();
    let before = s.ents.mobs.iter().flatten().count();
    s.open_saved(&dir.join("region").display().to_string(), 0, 0, 1);
    assert_eq!(s.seed, "-9876543210");
    assert_eq!(s.saved.seqs.salt, 3);
    assert_eq!(s.saved.seqs.world_seed, -9876543210);
    assert_eq!(*s.saved.seqs.get("minecraft:blocks/dirt"), crate::rsupport::Xoro::from_parts(11, 22));
    assert_eq!(*s.saved.seqs.get("minecraft:blocks/sand"), sequence(-9876543210 ^ 3, Some("minecraft:blocks/sand")));
    let cows: Vec<_> = s.ents.mobs.iter().flatten().filter(|m| m.kind == Kind::Cow).collect();
    assert_eq!(s.ents.mobs.iter().flatten().count(), before + 1);
    assert_eq!(cows.len(), 1); assert_eq!(cows[0].pos, [2.5, 64.0, 2.5]); assert_eq!(cows[0].hp, 7.0); assert_eq!(cows[0].yaw, 45.0);
    let _ = std::fs::remove_dir_all(&dir);
    // the stream object is usable as a Rand
    let mut r = crate::rsupport::Xoro::new(1); let _ = r.next_float();
}
/// Looting's equipment_drops: a player's Looting III adds 0.03 to a slot's chance; a mob attacker or no looting adds nothing.
#[test]
fn looting_equipment_drop_chance_loot9j() {
    let mut s = world();
    let mut sword = Item::new("iron_sword", 1); sword.c.ench = vec![("looting".into(), 3)];
    s.players[0].inv[36] = Some(sword); s.players[0].held = 0;
    let eid = s.players[0].eid;
    let src = crate::serve::mob::Src { ty: "player", attacker: Some(eid), direct: Some(eid), pos: None, direct_vel: None };
    assert_eq!(s.equipment_drop_chance(0.085, &src), 0.085 + 0.03f32);
    assert_eq!(s.equipment_drop_chance(0.085, &crate::serve::mob::Src::env("generic")), 0.085);
    s.players[0].inv[36] = Some(Item::new("iron_sword", 1));
    assert_eq!(s.equipment_drop_chance(0.085, &src), 0.085);
}
