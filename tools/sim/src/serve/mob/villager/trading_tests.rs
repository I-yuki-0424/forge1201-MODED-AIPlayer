//! Villager trading (unit 8f) against vanilla 1.21.1: VillagerTrades' draws, MerchantOffer's prices, the merchant menu, xp and levels,
//! restocking, reputation prices and the head shake (each test names what it holds to).
use super::behaviors::WorkAtPoi;
use super::gossip::GossipType;
use super::trades::*;
use super::*;
use crate::jrand::JRandom;
use crate::json::J;
use crate::serve::mob::brain::behavior::Task;
use crate::serve::mob::spawn;
use crate::serve::mob::tests::flat;
use crate::serve::tests::q;

fn world() -> Server { let mut s = flat(3); s.difficulty = 2; s }
fn vil(s: &Server, id: i32) -> &Vil { s.ents.get(id).and_then(|m| m.vil.as_deref()).expect("villager") }
fn vil_mut(s: &mut Server, id: i32) -> &mut Vil { s.ents.get_mut(id).and_then(|m| m.vil.as_deref_mut()).expect("villager") }
fn offers(s: &Server, id: i32) -> Vec<Offer> { vil(s, id).offers.clone().unwrap_or_default() }
/// A villager 1.5 blocks from player A with the profession and the offers given (None: made on demand).
fn trader(s: &mut Server, prof: Prof, o: Option<Vec<Offer>>) -> i32 {
    let id = spawn::summon(s, Kind::Villager, [0.5, 64.0, 2.0]);
    let v = vil_mut(s, id);
    v.set_prof(prof);
    v.offers = o;
    id
}
fn wheat_offer(max_uses: i32, xp: i32) -> Offer { Offer::new(Cost::new("wheat", 20), None, Item::new("emerald", 1), max_uses, xp, 0.05) }
fn packets(s: &Server, name: &str) -> Vec<J> { s.out.iter().filter(|p| p.at(1).s() == name).map(|p| p.at(2).clone()).collect() }
fn grid(s: &Server) -> Vec<Slot> { s.players[0].open.as_ref().map(|o| o.grid.clone()).unwrap_or_default() }
fn click(s: &mut Server, slot: i32, button: i32, mode: i32) {
    let (win, st) = s.players[0].open.as_ref().map_or((0, 0), |o| (o.id as i32, o.state));
    q(s, &format!(r#"{{"op":"click","p":"A","win":{},"state":{},"slot":{},"button":{},"mode":{},"changed":[],"carried":null}}"#, win, st, slot, button, mode));
}
fn count(s: &Server, item: &str) -> u32 { s.players[0].inv.iter().flatten().filter(|i| i.id == item).map(|i| i.n).sum() }
fn with<R>(s: &mut Server, id: i32, f: impl FnOnce(&mut Server, &mut Mob, &mut Brain) -> R) -> R {
    let i = s.ents.ix[&id];
    let mut m = s.ents.mobs[i].take().expect("mob");
    let mut br = m.brain.take().expect("brain");
    let r = f(s, &mut m, &mut br);
    m.brain = Some(br);
    s.ents.mobs[i] = Some(m);
    r
}

/// VillagerTrades.TRADES: the 13 professions with listings at all five levels (none for NONE and NITWIT), the list sizes of the Java's
/// arrays, and every item they name exists in 1.21.1's registry.
#[test]
fn trades_tables_match_villager_trades() {
    let s = world();
    let sizes: Vec<usize> = (1..=5).map(|l| listings(Prof::Farmer, l).map_or(0, |x| x.len())).collect();
    assert_eq!(sizes, [5, 3, 2, 7, 2]);
    assert_eq!((1..=5).map(|l| listings(Prof::Librarian, l).map_or(0, |x| x.len())).collect::<Vec<_>>(), [3, 3, 3, 4, 1]);
    assert_eq!((1..=5).map(|l| listings(Prof::Shepherd, l).map_or(0, |x| x.len())).collect::<Vec<_>>(), [5, 37, 21, 22, 1]);
    assert!(listings(Prof::None, 1).is_none() && listings(Prof::Nitwit, 1).is_none() && listings(Prof::Farmer, 6).is_none());
    let mut names = vec![];
    for p in Prof::ALL { for l in 1..=5 { if let Some(ls) = listings(p, l) {
        for x in ls { match *x {
            L::EmeraldForItems { item, .. } | L::ItemsForEmeralds { item, .. } | L::EnchantedItem { item, .. } | L::DyedArmor { item, .. } => names.push(item),
            L::ItemsAndEmeraldsToItems { from, to, .. } | L::TippedArrow { from, to, .. } => { names.push(from); names.push(to); }
            L::TypeItem { items, .. } => names.extend(items),
            _ => {}
        } }
    } } }
    assert!(names.len() > 250);
    for n in names { assert!(s.d.item_ix.contains_key(n), "{}", n); }
    assert_eq!((NON_TREASURE.len(), tradeable().len(), ARROW_POTIONS.len()), (35, 39, 41));
}

/// AbstractVillager.addOffersFromItemListings for a level-1 farmer and librarian with the villager's random seeded 42, against the Java's
/// draws written out: nextInt(size) of the listings left, and for EnchantBookForEmeralds nextInt(39) of #tradeable, Mth.nextInt(1, max)
/// for the level, 2 + nextInt(5 + 10 level) + 3 level emeralds (doubled for a treasure, at most 64), 12 uses, 0.2.
#[test]
fn trades_level1_offers_follow_the_seeded_draws() {
    let mut s = world();
    let f = trader(&mut s, Prof::Farmer, None);
    s.ents.get_mut(f).expect("f").rng = JRandom::new(42);
    let got = with(&mut s, f, |_, m, _| get_offers(m).cloned().unwrap_or_default());
    let mut h = JRandom::new(42);
    let mut left = vec![("wheat", 20), ("potato", 26), ("carrot", 22), ("beetroot", 15), ("bread", 1)];
    let mut want = vec![];
    for _ in 0..2 {
        let (it, n) = left.remove(h.next_int_b(left.len() as i32) as usize);
        want.push(if it == "bread" { Offer::new(Cost::new("emerald", 1), None, Item::new("bread", 6), 16, 1, 0.05) } else { Offer::new(Cost::new(it, n), None, Item::new("emerald", 1), 16, 2, 0.05) });
    }
    assert_eq!(got, want);
    assert_eq!(s.ents.get(f).expect("f").rng.state(), h.state());

    let l = trader(&mut s, Prof::Librarian, None);
    s.ents.get_mut(l).expect("l").rng = JRandom::new(42);
    let got = with(&mut s, l, |_, m, _| get_offers(m).cloned().unwrap_or_default());
    let mut h = JRandom::new(42);
    let mut left = vec!["paper", "book", "bookshelf"];
    let mut want = vec![];
    for _ in 0..2 {
        match left.remove(h.next_int_b(left.len() as i32) as usize) {
            "paper" => want.push(Offer::new(Cost::new("paper", 24), None, Item::new("emerald", 1), 16, 2, 0.05)),
            "bookshelf" => want.push(Offer::new(Cost::new("emerald", 9), None, Item::new("bookshelf", 1), 12, 1, 0.05)),
            _ => {
                let tr = tradeable();
                let e = ench(tr[h.next_int_b(39) as usize]).expect("ench");
                let k = if e.max > 1 { h.next_int_b(e.max) + 1 } else { 1 };
                let mut p = 2 + h.next_int_b(5 + k * 10) + 3 * k;
                if TREASURE.contains(&e.name) { p *= 2; }
                let mut b = Item::new("enchanted_book", 1);
                b.c.stored.push((e.name.to_string(), k));
                want.push(Offer::new(Cost::new("emerald", p.min(64) as u32), Some(Cost::new("book", 1)), b, 12, 1, 0.2));
            }
        }
    }
    assert_eq!(got, want);
    assert_eq!(s.ents.get(l).expect("l").rng.state(), h.state());
}

/// EnchantedItemForEmeralds' EnchantmentHelper.enchantItem on a fishing rod (enchantability 1) at 5 + nextInt(15): the two nextInt(1), the
/// +-15 % floats, then of #on_traded_equipment only unbreaking fits a level of 6 .. 14 rounded (luck of the sea and lure start at 15:
/// above 14 they compete; unbreaking II from 13), one weighted pick, nextInt(50) and nothing compatible left. DyedItemColor.applyDyes for one and two dyes.
#[test]
fn trades_enchanted_rod_and_dyed_armor_draws() {
    for seed in 0..40 {
        let mut r = JRandom::new(seed);
        let o = L::EnchantedItem { item: "fishing_rod", base: 3, max_uses: 3, xp: 10, pm: 0.2 }.get_offer(VType::Plains, &mut r).expect("offer");
        let mut h = JRandom::new(seed);
        let i0 = 5 + h.next_int_b(15);
        let mut i = i0 + 1 + h.next_int_b(1) + h.next_int_b(1);
        let f = (h.next_float() + h.next_float() - 1.0) * 0.15;
        i = (((i as f32 + i as f32 * f) as f64) + 0.5).floor() as i32;
        let av = available(i, "fishing_rod", &NON_TREASURE);
        let total: i32 = av.iter().map(|e| e.0.weight).sum();
        let mut want = vec![];
        if total > 0 {
            let mut j = h.next_int_b(total);
            for e in &av { j -= e.0.weight; if j < 0 { want.push((e.0.name.to_string(), e.1)); break; } }
            if i <= 14 { assert!(want.len() == 1 && want[0].0 == "unbreaking" && want[0].1 == if i >= 13 { 2 } else { 1 }); let _ = h.next_int_b(50); assert_eq!(r.state(), h.state(), "seed {}", seed); }
        }
        if i <= 14 { assert_eq!(o.result.c.ench, want); }
        assert_eq!((o.a, o.max_uses, o.xp, o.pm), (Cost::new("emerald", (3 + i0) as u32), 3, 10, 0.2));
    }
    assert_eq!(apply_dyes(&[0]), 16383998);
    assert_eq!(apply_dyes(&[0, 15]), (139 << 16) | (142 << 8) | 144);
}

/// MerchantOffer.getCostA: count + max(0, floor(count x demand x priceMultiplier)) + specialPriceDiff clamped to 1 .. 64; updateDemand
/// (demand + uses - (maxUses - uses)); costB keeps its base count.
#[test]
fn trades_cost_a_with_demand_and_special_price() {
    let s = world();
    let mut o = wheat_offer(16, 2);
    assert_eq!(o.cost_a(&s.d).n, 20);
    o.uses = 16; o.update_demand();
    assert_eq!(o.demand, 16);
    assert_eq!(o.cost_a(&s.d).n, 20 + 16);                 // floor(320 x 0.05)
    o.special = -5;
    assert_eq!(o.cost_a(&s.d).n, 31);
    o.special = -100;
    assert_eq!(o.cost_a(&s.d).n, 1);
    o.special = 0; o.demand = 200;
    assert_eq!(o.cost_a(&s.d).n, 64);
    o.demand = -30;
    assert_eq!(o.cost_a(&s.d).n, 20);                      // a negative demand adds nothing
    let mut b = Offer::new(Cost::new("emerald", 5), Some(Cost::new("book", 1)), Item::new("enchanted_book", 1), 12, 1, 0.2);
    b.uses = 0; b.update_demand();
    assert_eq!(b.demand, -12);
    b.demand = 3;
    assert_eq!((b.cost_a(&s.d).n, b.cost_b().map(|x| x.n)), (5 + 3, Some(1)));
    assert!(b.satisfied_by(&Some(Item::new("emerald", 8)), &Some(Item::new("book", 1)), &s.d));
    assert!(!b.satisfied_by(&Some(Item::new("emerald", 7)), &Some(Item::new("book", 1)), &s.d));
    assert!(!b.satisfied_by(&Some(Item::new("emerald", 8)), &None, &s.d));
}

/// A whole trade through the merchant menu: the right click opens `merchant` with the villager's type name and sends merchant_offers;
/// select_trade moves the wheat into the first payment slot (tryMoveItems) and the result shows; a click on the result takes the emerald,
/// pays 20 wheat, counts a use and the villager's xp; a shift click trades again while the wheat lasts; closing puts the rest back, the
/// villager stops trading, and its next tick makes the TRADE gossip (2) with entity event 14.
#[test]
fn trades_full_trade_through_the_menu() {
    let mut s = world();
    // one tick unemployed first, so that the player tracks the villager (entity_status goes to watchers)
    let id = trader(&mut s, Prof::None, None);
    q(&mut s, r#"{"op":"tick"}"#);
    let v = vil_mut(&mut s, id);
    v.set_prof(Prof::Farmer);
    v.offers = Some(vec![wheat_offer(16, 2)]);
    s.players[0].inv[36] = Some(Item::new("wheat", 64));
    s.out.clear();
    s.interact_entity(0, id, 0);
    let ow = packets(&s, "open_window");
    assert_eq!((ow.len(), ow[0].get("inventoryType").s(), ow[0].get("windowTitle").s()), (1, "merchant", "entity.minecraft.villager.farmer"));
    let mo = packets(&s, "merchant_offers");
    assert_eq!((mo[0].get("offers").arr().len(), mo[0].get("level").i(), mo[0].get("offers").at(0).get("a").get("n").i()), (1, 1, 20));
    assert_eq!(vil(&s, id).trading, Some(s.players[0].eid));
    q(&mut s, r#"{"op":"select_trade","p":"A","slot":0}"#);
    assert_eq!(grid(&s), vec![Some(Item::new("wheat", 64)), None, Some(Item::new("emerald", 1))]);
    assert_eq!(s.players[0].inv[36], None);
    click(&mut s, 2, 0, 0);
    let o = s.players[0].open.as_ref().expect("open");
    assert_eq!(o.carried, Some(Item::new("emerald", 1)));
    assert_eq!(grid(&s), vec![Some(Item::new("wheat", 44)), None, Some(Item::new("emerald", 1))]);
    assert_eq!((offers(&s, id)[0].uses, vil(&s, id).xp, vil(&s, id).last_traded), (1, 2, Some(s.players[0].eid)));
    click(&mut s, 2, 0, 1);
    assert_eq!(grid(&s), vec![Some(Item::new("wheat", 4)), None, None]);
    assert_eq!((offers(&s, id)[0].uses, vil(&s, id).xp), (3, 6));
    q(&mut s, r#"{"op":"close","p":"A"}"#);
    assert!(s.players[0].open.is_none() && vil(&s, id).trading.is_none());
    assert_eq!((count(&s, "emerald"), count(&s, "wheat")), (3, 4));
    let out = format!("{:?}", q(&mut s, r#"{"op":"tick"}"#));
    assert_eq!(s.villager_reputation(id, s.players[0].eid), 2);
    assert!(out.contains("entity_status") && vil(&s, id).last_traded.is_none());
}

/// MerchantOffer.isOutOfStock: an offer of one use, used, shows no result though the payment is there (updateSellItem keeps it as the
/// active offer), a click on the empty result does nothing, and the offers resent say it is disabled.
#[test]
fn trades_max_uses_locks_the_offer() {
    let mut s = world();
    let id = trader(&mut s, Prof::Farmer, Some(vec![wheat_offer(1, 2)]));
    s.players[0].inv[36] = Some(Item::new("wheat", 64));
    s.interact_entity(0, id, 0);
    q(&mut s, r#"{"op":"select_trade","p":"A","slot":0}"#);
    click(&mut s, 2, 0, 0);
    assert_eq!(grid(&s), vec![Some(Item::new("wheat", 44)), None, None]);
    assert!(offers(&s, id)[0].out_of_stock());
    assert_eq!(s.players[0].open.as_ref().and_then(|o| o.merchant).map(|m| m.active), Some(Some(0)));
    s.players[0].open.as_mut().expect("open").carried = None;
    click(&mut s, 2, 0, 0);
    assert_eq!(grid(&s)[0], Some(Item::new("wheat", 44)));
    assert_eq!((offers(&s, id)[0].uses, vil(&s, id).xp), (1, 2));
    assert!(offers(&s, id)[0].json().get("out").b());
}

/// Villager.rewardTradeXp at the level's threshold (10 for level 1): updateMerchantTimer 40 and increaseProfessionLevelOnUpdate; the timer
/// runs only while nobody trades, and after 40 ticks increaseMerchantCareer makes level 2 and updateTrades adds two level-2 offers.
#[test]
fn trades_xp_and_level_up_after_the_timer() {
    let mut s = world();
    let id = trader(&mut s, Prof::Farmer, Some(vec![wheat_offer(16, 10)]));
    s.players[0].inv[36] = Some(Item::new("wheat", 64));
    s.interact_entity(0, id, 0);
    q(&mut s, r#"{"op":"select_trade","p":"A","slot":0}"#);
    click(&mut s, 2, 0, 0);
    assert_eq!((vil(&s, id).xp, vil(&s, id).merchant_timer, vil(&s, id).level_up, vil(&s, id).level), (10, 40, true, 1));
    for _ in 0..5 { q(&mut s, r#"{"op":"tick"}"#); }
    assert_eq!(vil(&s, id).merchant_timer, 40, "no countdown while trading");
    q(&mut s, r#"{"op":"close","p":"A"}"#);
    for _ in 0..39 { q(&mut s, r#"{"op":"tick"}"#); }
    assert_eq!((vil(&s, id).level, vil(&s, id).merchant_timer), (1, 1));
    q(&mut s, r#"{"op":"tick"}"#);
    let v = vil(&s, id);
    assert_eq!((v.level, v.merchant_timer, v.level_up), (2, 0, false));
    let o = offers(&s, id);
    assert_eq!(o.len(), 3);
    let l2 = ["pumpkin", "pumpkin_pie", "apple"];
    assert!(o[1..].iter().all(|x| l2.contains(&x.a.item.as_str()) || l2.contains(&x.result.id.as_str())), "{:?}", o);
    assert_eq!((min_xp_per_level(2), max_xp_per_level(2), max_xp_per_level(5), can_level_up(5)), (10, 70, 0, false));
}

/// WorkAtPoi.start -> Villager.shouldRestock / restock at the job site: the first restock of a window (updateDemand, uses reset,
/// lastRestockGameTime, one restock), a second only 2400 ticks later, at most two, and a new window after 12000 ticks
/// (resetNumberOfRestocks: catchUpDemand with no restocks missed, the count back to 0).
#[test]
fn trades_restock_at_the_job_site() {
    let mut s = world();
    let bread = Offer::new(Cost::new("emerald", 1), None, Item::new("bread", 6), 16, 1, 0.05);
    let id = trader(&mut s, Prof::Farmer, Some(vec![wheat_offer(16, 2), bread]));
    for (k, u) in [(0, 16), (1, 3)] { vil_mut(&mut s, id).offers.as_mut().expect("o")[k].uses = u; }
    let work = |s: &mut Server| with(s, id, |s, m, br| { br.put(Mem::JobSite, gval([1, 64, 2])); let t = s.game_time(); WorkAtPoi { composter: false, last_check: 0 }.start(s, m, br, t); });
    work(&mut s);
    let o = offers(&s, id);
    assert_eq!((o[0].uses, o[0].demand, o[1].uses, o[1].demand), (0, 16, 0, -10));
    assert_eq!(o[0].cost_a(&s.d).n, 36);
    assert_eq!((vil(&s, id).restocks_today, vil(&s, id).last_restock), (1, 6000));
    vil_mut(&mut s, id).offers.as_mut().expect("o")[0].uses = 5;
    work(&mut s);
    assert_eq!(offers(&s, id)[0].uses, 5, "not 2400 ticks after the last");
    s.s.tick = 8401;
    work(&mut s);
    assert_eq!((offers(&s, id)[0].uses, offers(&s, id)[0].demand, vil(&s, id).restocks_today), (0, 16 + 5 - 11, 2));
    vil_mut(&mut s, id).offers.as_mut().expect("o")[0].uses = 4;
    s.s.tick = 11000;
    work(&mut s);
    assert_eq!(offers(&s, id)[0].uses, 4, "two restocks a window");
    s.s.tick = 8401 + 12001;
    work(&mut s);
    assert_eq!((offers(&s, id)[0].uses, vil(&s, id).restocks_today, vil(&s, id).last_restock), (0, 1, 8401 + 12001));
}

/// Villager.updateSpecialPrices: a major positive gossip of 20 (reputation 5 x 20 = 100) lowers each offer by floor(100 x priceMultiplier):
/// 5 for 0.05, 20 for 0.2 (clamped at 1 emerald); the prices go to the client in merchant_offers and are reset when trading stops.
#[test]
fn trades_reputation_lowers_prices() {
    let mut s = world();
    let chest = Offer::new(Cost::new("emerald", 9), None, Item::new("iron_chestplate", 1), 12, 1, 0.2);
    let id = trader(&mut s, Prof::Armorer, Some(vec![wheat_offer(16, 2), chest]));
    let u = uuid_of(&s, s.players[0].eid);
    vil_mut(&mut s, id).gossips.add(u, GossipType::MajorPositive, 20);
    assert_eq!(s.villager_reputation(id, s.players[0].eid), 100);
    s.out.clear();
    s.interact_entity(0, id, 0);
    let o = offers(&s, id);
    assert_eq!((o[0].special, o[1].special), (-5, -20));
    assert_eq!((o[0].cost_a(&s.d).n, o[1].cost_a(&s.d).n), (15, 1));
    let mo = packets(&s, "merchant_offers");
    assert_eq!((mo[0].get("offers").at(0).get("special").i(), mo[0].get("offers").at(1).get("special").i()), (-5, -20));
    q(&mut s, r#"{"op":"close","p":"A"}"#);
    let o = offers(&s, id);
    assert_eq!((o[0].special, o[1].special), (0, 0));
}

/// Villager.mobInteract without offers: an unemployed or nitwit adult shakes its head on the main hand (unhappy 40, the VILLAGER_NO
/// pitch draws) and opens nothing, the offhand click is consumed quietly; a baby is unhappy whatever it trades; a sleeping or trading
/// villager is a PASS.
#[test]
fn trades_no_offers_head_shake() {
    let mut s = world();
    let id = trader(&mut s, Prof::None, None);
    s.out.clear();
    s.interact_entity(0, id, 1);
    assert_eq!(vil(&s, id).unhappy, 0);
    let r0 = s.ents.get(id).expect("v").rng.state();
    s.interact_entity(0, id, 0);
    assert_eq!(vil(&s, id).unhappy, 40);
    assert_ne!(s.ents.get(id).expect("v").rng.state(), r0, "the pitch draws");
    assert!(packets(&s, "open_window").is_empty() && s.players[0].open.is_none());
    assert_eq!(vil(&s, id).offers, Some(vec![]));
    let n = trader(&mut s, Prof::Nitwit, None);
    s.interact_entity(0, n, 0);
    assert_eq!(vil(&s, n).unhappy, 40);
    let b = trader(&mut s, Prof::Farmer, Some(vec![wheat_offer(16, 2)]));
    let m = s.ents.get_mut(b).expect("b");
    m.own.age = -24000; m.baby = true;
    s.interact_entity(0, b, 0);
    assert_eq!(vil(&s, b).unhappy, 40);
    assert!(s.players[0].open.is_none());
}
