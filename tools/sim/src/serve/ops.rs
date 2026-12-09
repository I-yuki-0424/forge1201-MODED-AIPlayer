//! Unit h-op (TASK-20261208-094): the operators' list, `op` / `deop`, the permission level, and the permission levels of the commands a person types.
//! Ports PlayerList.op / deop / sendPlayerPermissionLevel / isOp, MinecraftServer.getProfilePermissions, OpCommand, DeOpCommands, ServerOpList and the
//! `requires(hasPermission(n))` of the vanilla command classes. RCON and the harnesses are the console (level 4, nothing checked); only a person's
//! chat command (SIM_HUMAN, `{"op":"cmd","as":NAME}`) is checked, so the bots' streams are as before.
//! Persistence: SIM_OPS_FILE (ops.json, vanilla's array of {uuid,name,level,bypassesPlayerLimit}) is read at start and written at every change;
//! SIM_OPS=name,name adds names at start; SIM_OP_LEVEL is server.properties op-permission-level (default 4).
use super::{commands::UNKNOWN, Server};
use crate::json::{self, J};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Default)]
pub struct Ops {
    /// name -> level (ServerOpListEntry.level)
    pub list: BTreeMap<String, u8>,
    file: Option<PathBuf>,
    /// DedicatedServerProperties.opPermissionLevel (MinecraftServer.getOperatorUserPermissionLevel)
    pub level: u8,
}

impl Ops {
    pub fn from_env() -> Ops {
        let level = std::env::var("SIM_OP_LEVEL").ok().and_then(|v| v.parse::<u8>().ok()).filter(|l| (1..=4).contains(l)).unwrap_or(4);
        let mut o = Ops { list: BTreeMap::new(), file: std::env::var("SIM_OPS_FILE").ok().filter(|p| !p.is_empty()).map(PathBuf::from), level };
        if let Some(t) = o.file.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) { o.list = parse_file(&t); }
        let mut changed = false;
        for n in std::env::var("SIM_OPS").unwrap_or_default().split(',').map(str::trim).filter(|n| !n.is_empty()) {
            if !o.list.contains_key(n) { o.list.insert(n.to_string(), level); changed = true; }
        }
        if changed { o.save(); }
        o
    }
    /// An empty list with a file (tests).
    pub fn with_file(file: PathBuf) -> Ops { let mut o = Ops { file: Some(file), level: 4, ..Default::default() }; if let Ok(t) = std::fs::read_to_string(o.file.as_ref().unwrap()) { o.list = parse_file(&t); } o }
    /// StoredUserList.save: the whole list, through a temporary file (an error is only logged: the list stays in memory).
    fn save(&self) {
        let Some(p) = &self.file else { return };
        let a = J::Arr(self.list.iter().map(|(n, l)| J::o(vec![("uuid", J::st(&uuid_str(super::players::offline_uuid(n)))), ("name", J::st(n)), ("level", J::n(*l as f64)), ("bypassesPlayerLimit", J::Bool(false))])).collect());
        let tmp = p.with_extension("tmp");
        if let Err(e) = std::fs::write(&tmp, a.dump()).and_then(|_| std::fs::rename(&tmp, p)) { eprintln!("[sim] cannot save {}: {e}", p.display()); }
    }
}

fn uuid_str(u: u128) -> String { let h = format!("{u:032x}"); format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]) }
fn parse_file(t: &str) -> BTreeMap<String, u8> {
    let mut m = BTreeMap::new();
    if let Ok(a) = json::parse(t) { for e in a.arr() { let n = e.get("name").s(); if !n.is_empty() { m.insert(n.to_string(), (e.get("level").i()).clamp(0, 4) as u8); } } }
    m
}

/// The permission level a command's root node requires (the `requires(hasPermission(n))` of its class in net.minecraft.server.commands;
/// 0: list, msg / tell / w, me, teammsg / tm, trigger, which have none; `seed` needs 2 on a dedicated server).
pub fn command_level(cmd: &str) -> u8 {
    match cmd.trim_start_matches('/') {
        "list" | "msg" | "tell" | "w" | "me" | "teammsg" | "tm" | "trigger" => 0,
        // PublishCommand, StopCommand, SaveOn/Off/AllCommand, JfrCommand, PerfCommand
        "publish" | "stop" | "save-on" | "save-off" | "save-all" | "jfr" | "perf" => 4,
        // BanPlayerCommands, DeOpCommands, OpCommand, KickCommand, PardonCommand, BanIpCommands, PardonIpCommand, BanListCommands, WhitelistCommand,
        // DebugCommand, DebugConfigCommand, RaidCommand, TickCommand, SetPlayerIdleTimeoutCommand, TransferCommand
        "ban" | "deop" | "op" | "kick" | "pardon" | "ban-ip" | "pardon-ip" | "banlist" | "whitelist" | "debug" | "debugconfig" | "raid" | "tick" | "setidletimeout" | "transfer" => 3,
        _ => 2,
    }
}

impl Server {
    /// MinecraftServer.getProfilePermissions: the level in the ops list, 0 for anybody else.
    pub fn op_level(&self, name: &str) -> u8 { self.ops.list.get(name).copied().unwrap_or(0) }
    /// PlayerList.sendPlayerPermissionLevel's byte: ClientboundEntityEventPacket 24 + level (level 4 and more: 28, 0: 24).
    pub fn perm_event(level: u8) -> i8 { 24 + level.min(4) as i8 }
    fn send_perm(&mut self, name: &str) {
        let Some(pi) = self.pidx(name) else { return };
        let (eid, l) = (self.players[pi].eid, self.op_level(name));
        self.send(pi, "entity_status", J::o(vec![("entityId", J::n(eid as f64)), ("entityStatus", J::n(Self::perm_event(l) as f64))]));
    }
    /// A command typed by the person `who` (ServerPlayer as the source; the root's level is checked, as the dispatcher's `requires` does):
    /// without the level the command does not parse (Commands.performCommand: "Unknown or incomplete command", sent to the person).
    pub fn player_command(&mut self, who: &str, line: &str) -> String {
        let root = line.trim().trim_start_matches('/').split(' ').next().unwrap_or("");
        if self.op_level(who) < command_level(root) {
            if let Some(pi) = self.pidx(who) { self.say(pi, "command.unknown.command", UNKNOWN, false); }
            return UNKNOWN.into();
        }
        self.command(line)
    }
    /// OpCommand / DeOpCommands: `targets` is names or selectors (GameProfileArgument).
    pub(super) fn op_command(&mut self, w: &[String], op: bool, ctx: super::commands::Ctx) -> String {
        let sel = w.get(1).map(|s| s.as_str()).unwrap_or("");
        if sel.is_empty() { return UNKNOWN.into(); }
        let names: Vec<String> = if sel.starts_with('@') { self.targets(sel, ctx).into_iter().map(|i| self.players[i].name.clone()).collect() } else { vec![sel.to_string()] };
        if names.is_empty() { return "No player was found".into(); }
        let mut n = 0;
        for name in &names {
            if self.ops.list.contains_key(name) == op { continue; }
            // PlayerList.op / deop: the entry (level = op-permission-level), then the level to the player if online
            if op { let l = self.ops.level; self.ops.list.insert(name.clone(), l); } else { self.ops.list.remove(name); }
            self.ops.save();
            self.send_perm(name);
            n += 1;
        }
        match (n, op) {
            (0, true) => "Nothing changed. The player already is an operator".into(),
            (0, false) => "Nothing changed. The player is not an operator".into(),
            (_, true) => format!("Made {} a server operator", names[0]),
            (_, false) => format!("Made {} no longer a server operator", names[0]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serve::tests::{cmd, q, world};

    fn status(a: &J) -> Vec<(i64, i64)> { a.get("out").arr().iter().filter(|p| p.at(1).s() == "entity_status").map(|p| (p.at(2).get("entityId").i(), p.at(2).get("entityStatus").i())).collect() }

    #[test]
    fn opsh_op_deop_send_the_permission_event_and_persist() {
        let f = std::env::temp_dir().join(format!("opsh-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&f);
        let mut s = world();
        s.ops = Ops::with_file(f.clone());
        q(&mut s, r#"{"op":"join","p":"Seia_Y"}"#);
        let eid = s.players[s.pidx("Seia_Y").expect("joined")].eid as i64;
        assert_eq!(s.op_level("Seia_Y"), 0);
        let a = q(&mut s, r#"{"op":"cmd","line":"op Seia_Y"}"#);
        assert_eq!(a.get("out_text").s(), "Made Seia_Y a server operator");
        assert_eq!(status(&a), vec![(eid, 28)], "EntityEvent 24 + 4");
        assert_eq!(s.op_level("Seia_Y"), 4);
        assert_eq!(cmd(&mut s, "op Seia_Y"), "Nothing changed. The player already is an operator");
        // the list is a file like ops.json, and a restart reads it
        let t = std::fs::read_to_string(&f).expect("file");
        assert!(t.contains(r#""name":"Seia_Y""#) && t.contains(r#""level":4"#) && t.contains(r#""uuid":""#), "{t}");
        assert_eq!(Ops::with_file(f.clone()).list.get("Seia_Y"), Some(&4));
        let a = q(&mut s, r#"{"op":"cmd","line":"deop Seia_Y"}"#);
        assert_eq!(a.get("out_text").s(), "Made Seia_Y no longer a server operator");
        assert_eq!(status(&a), vec![(eid, 24)], "level 0: 24");
        assert_eq!(cmd(&mut s, "deop Seia_Y"), "Nothing changed. The player is not an operator");
        assert!(Ops::with_file(f.clone()).list.is_empty());
        // a name that is not online is listed without a packet; `@a` reaches the players
        let a = q(&mut s, r#"{"op":"cmd","line":"op Later"}"#);
        assert!(status(&a).is_empty() && s.op_level("Later") == 4);
        // the world's player A comes first (the message names the first target, as OpCommand does)
        assert_eq!(cmd(&mut s, "op @a"), "Made A a server operator");
        assert_eq!(s.op_level("Seia_Y"), 4);
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn opsh_a_person_without_the_level_is_refused_as_the_dispatcher_does() {
        let mut s = world();
        q(&mut s, r#"{"op":"join","p":"Seia_Y"}"#);
        // the console (no `as`) is level 4; a person is 0 until opped
        let a = q(&mut s, r#"{"op":"cmd","as":"Seia_Y","line":"gamemode creative Seia_Y"}"#);
        assert_eq!(a.get("out_text").s(), UNKNOWN);
        let pi = s.pidx("Seia_Y").expect("joined");
        assert_eq!(s.players[pi].gm, 0, "no effect");
        assert!(a.get("out").arr().iter().any(|p| p.at(1).s() == "system_chat"), "the refusal is told to the person");
        assert!(q(&mut s, r#"{"op":"cmd","as":"Seia_Y","line":"list"}"#).get("out_text").s().starts_with("There are"), "list needs no level");
        assert_eq!(q(&mut s, r#"{"op":"cmd","as":"Seia_Y","line":"op Seia_Y"}"#).get("out_text").s(), UNKNOWN, "op needs 3");
        cmd(&mut s, "op Seia_Y");
        q(&mut s, r#"{"op":"cmd","as":"Seia_Y","line":"gamemode creative Seia_Y"}"#);
        assert_eq!(s.players[pi].gm, 1);
        // op-permission-level 2: commands of level 2 only
        s.ops.list.insert("Seia_Y".into(), 2);
        assert_eq!(q(&mut s, r#"{"op":"cmd","as":"Seia_Y","line":"deop Seia_Y"}"#).get("out_text").s(), UNKNOWN);
        assert_eq!(Server::perm_event(2), 26);
        assert_eq!([command_level("stop"), command_level("kick"), command_level("tp"), command_level("tell")], [4, 3, 2, 0]);
    }
}
