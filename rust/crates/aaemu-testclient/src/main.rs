//! `aaemu-testclient` - headless ArcheAge client bot (3.5 modules and inherited 1.2 scenarios).
//!
//! ```text
//! aaemu-testclient run    [--config F] [--login H:P] [--user U] [--password P] [--otp CODE] [--character C]
//!                         [--scenario login|lobby|edit|full|combat|npc-return|mate-revive|questitem|doodad|plant|cometsboon|stonethrow|ghost|lunafrost|portal|socket|craft|reconnect|busy|load]
//!                         [--out capture.jsonl]
//!                         [--npc-return-distance M] [--npc-return-away-secs S]
//!                         [--revive-method repair|skill|none]   (mate-revive; GM account needed)
//! aaemu-testclient parity [--config F] --a H:P --b H:P [--a-label cs] [--b-label rs]
//!                         [--user U] [--scenario full] [--masks masks.json] [--out-dir D]
//!                         [--rounds N]
//! aaemu-testclient diff   --a capA.jsonl --b capB.jsonl [--masks masks.json]
//! aaemu-testclient load   [--config F] [--login H:P] --bots N [--prefix load] [--ramp-ms 20]
//!                         [--scenario load|busy] [--busy-secs 300]
//! aaemu-testclient ddos   [--login H:P] [--game H:P] [--stream H:P] [--health H:P]
//!                         [--count N] [--wait-secs S]
//!                         [--auth-user U] [--auth-password P] [--auth-character C]
//!                         Check post-flood world entry, local chat, and ping with account Uh.
//!                         Account Ur first sends chat and movement above the request limits.
//! aaemu-testclient verify --suite file.vtest [--login H:P] [--password P] [--list-bots]
//!                         Run one live verification suite (see Docs/wiki/Verification.md).
//! aaemu-testclient control --describe
//! aaemu-testclient control --config private.json --login H:P --capture game.jsonl
//!                          [--deadline-ms 570000]
//! ```
//!
//! Settings come from `--config` (JSON, see `testclient.example.json`), then the flags. Keep
//! real test credentials in a git-ignored `testclient.local.json`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::Duration;

use aaemu_testclient::ddos::{self, DdosConfig};
use aaemu_testclient::diff::{self, DiffConfig};
use aaemu_testclient::load;
use aaemu_testclient::record::{self, Recorder};
use aaemu_testclient::scenario::{self, BotConfig, Kind, Outcome};
use aaemu_testclient::verify;
use anyhow::{bail, Context};
use tracing_subscriber::EnvFilter;

mod control;

struct Args {
    cmd: String,
    flags: HashMap<String, String>,
}

impl Args {
    fn parse() -> anyhow::Result<Self> {
        const SWITCHES: &[&str] = &["list-bots", "describe", "mmo-spread-gm"];
        let mut it = std::env::args().skip(1);
        let cmd = it.next().unwrap_or_else(|| "help".into());
        let argv: Vec<String> = it.collect();
        let mut flags = HashMap::new();
        let mut i = 0;
        while i < argv.len() {
            let a = &argv[i];
            let Some(k) = a.strip_prefix("--") else {
                bail!("unexpected argument '{a}'");
            };
            // Boolean switches take no value; every other flag needs one.
            let v = if SWITCHES.contains(&k) {
                i += 1;
                String::new()
            } else {
                let v = argv
                    .get(i + 1)
                    .with_context(|| format!("--{k} needs a value"))?;
                i += 2;
                v.clone()
            };
            flags.insert(k.to_string(), v);
        }
        Ok(Self { cmd, flags })
    }
    fn get(&self, k: &str) -> Option<&str> {
        self.flags.get(k).map(String::as_str)
    }
    fn has(&self, k: &str) -> bool {
        self.flags.contains_key(k)
    }
}

fn bot_config(args: &Args) -> anyhow::Result<BotConfig> {
    bot_config_with(args, read_config)
}

fn read_config(path: &str) -> anyhow::Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("reading {path}"))
}

fn control_config(
    args: &Args,
    read: impl FnOnce(&str) -> anyhow::Result<String>,
) -> anyhow::Result<BotConfig> {
    // Discard the entire cause chain. Serde errors can quote a value supplied for password
    // (e.g. an unquoted number), and main's Result termination uses Debug formatting.
    bot_config_with(args, read).map_err(|_| anyhow::anyhow!("invalid control config"))
}

fn bot_config_with(
    args: &Args,
    read: impl FnOnce(&str) -> anyhow::Result<String>,
) -> anyhow::Result<BotConfig> {
    let mut v: serde_json::Value = match args.get("config") {
        Some(p) => serde_json::from_str(&read(p)?)?,
        None => serde_json::json!({}),
    };
    let obj = v.as_object_mut().context("config must be a JSON object")?;
    for (flag, key) in [
        ("login", "login"),
        ("user", "user"),
        ("password", "password"),
        ("otp", "otp"),
        ("character", "character"),
    ] {
        if let Some(x) = args.get(flag) {
            obj.insert(key.into(), x.into());
        }
    }
    for (flag, key) in [
        ("skill", "skill_id"),
        ("quest", "quest_id"),
        ("gs", "game_server_id"),
        ("reconnect-cookie", "reconnect_cookie"),
    ] {
        if let Some(x) = args.get(flag) {
            obj.insert(key.into(), x.parse::<u64>()?.into());
        }
    }
    if let Some(x) = args.get("busy-secs") {
        obj.insert("busy_secs".into(), x.parse::<u64>()?.into());
    }
    if let Some(x) = args.get("timeout-secs") {
        obj.insert("timeout_secs".into(), x.parse::<u64>()?.into());
    }
    if args.has("mmo-spread-gm") {
        obj.insert("mmo_spread_gm".into(), true.into());
    }
    if let Some(x) = args.get("mmo-move-ms") {
        obj.insert("mmo_move_interval_ms".into(), x.parse::<u64>()?.into());
    }
    if let Some(x) = args.get("mmo-ping-secs") {
        obj.insert("mmo_ping_every_secs".into(), x.parse::<u64>()?.into());
    }
    if let Some(x) = args.get("mmo-chat-secs") {
        obj.insert("mmo_chat_every_secs".into(), x.parse::<u64>()?.into());
    }
    if let Some(x) = args.get("latency-ms") {
        obj.insert("latency_ms".into(), x.parse::<u64>()?.into());
    }
    if let Some(x) = args.get("jitter-ms") {
        obj.insert("jitter_ms".into(), x.parse::<u64>()?.into());
    }
    if let Some(x) = args.get("npc-return-distance") {
        obj.insert("npc_return_distance".into(), x.parse::<f64>()?.into());
    }
    if let Some(x) = args.get("npc-return-away-secs") {
        obj.insert("npc_return_away_secs".into(), x.parse::<u64>()?.into());
    }
    if let Some(x) = args.get("revive-method") {
        obj.insert(
            "revive_method".into(),
            x.parse::<scenario::ReviveMethod>()
                .map(|_| x.to_string())?
                .into(),
        );
    }
    obj.entry("login").or_insert("127.0.0.1:1237".into());
    obj.entry("password").or_insert("testpass".into());
    if args.cmd == "load" {
        let prefix = args.get("prefix").unwrap_or("load");
        obj.entry("user").or_insert(prefix.into());
    }
    if !obj.contains_key("character") {
        let user = obj
            .get("user")
            .and_then(|u| u.as_str())
            .unwrap_or("bot")
            .to_string();
        obj.insert("character".into(), user.into());
    }
    Ok(serde_json::from_value(v)?)
}

fn ddos_auth_config(args: &Args, login: &str, suffix: char) -> anyhow::Result<Option<BotConfig>> {
    let Some(base_user) = args.get("auth-user") else {
        return Ok(None);
    };
    if base_user.is_empty()
        || base_user.len() > 31
        || !base_user.bytes().all(|c| c.is_ascii_alphanumeric())
    {
        bail!("--auth-user must be 1 to 31 ASCII letters or digits to allow the one-letter suffix");
    }
    let user = format!("{base_user}{suffix}");
    let config = serde_json::json!({
        "login": login,
        "user": user,
        "password": args.get("auth-password").unwrap_or("testpass"),
        "character": match (args.get("auth-character"), suffix) {
            (Some(name), 'h') => name,
            _ => &user,
        },
    });
    Ok(Some(serde_json::from_value(config)?))
}

fn print_outcome(label: &str, o: &Outcome) {
    for s in &o.steps {
        println!(
            "[{label}] {:<5} {:<20} {:>6} ms  {}",
            if s.ok { "ok" } else { "FAIL" },
            s.name,
            s.ms,
            s.note
        );
    }
}

fn vars_path(capture: &Path) -> PathBuf {
    capture.with_extension("vars.json")
}

async fn run_one(
    kind: Kind,
    cfg: &BotConfig,
    out: Option<&Path>,
    label: &str,
) -> anyhow::Result<Outcome> {
    let rec = Recorder::new(true);
    let o = scenario::run(kind, cfg, &rec).await;
    print_outcome(label, &o);
    if let Some(p) = out {
        rec.save(p)?;
        std::fs::write(vars_path(p), serde_json::to_string_pretty(&o.vars)?)?;
        println!(
            "[{label}] {} frames captured to {}",
            rec.events().len(),
            p.display()
        );
    }
    Ok(o)
}

fn load_masks(args: &Args) -> anyhow::Result<DiffConfig> {
    Ok(match args.get("masks") {
        Some(p) => serde_json::from_str(&std::fs::read_to_string(p)?)?,
        None => DiffConfig::default(),
    })
}

fn read_vars(capture: &Path) -> BTreeMap<String, u64> {
    std::fs::read_to_string(vars_path(capture))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn diff_files(a: &Path, b: &Path, cfg: &DiffConfig, la: &str, lb: &str) -> anyhow::Result<usize> {
    let ea = record::load(a)?;
    let eb = record::load(b)?;
    let r = diff::diff(&ea, &read_vars(a), &eb, &read_vars(b), cfg);
    println!("{}", r.render(la, lb));
    Ok(r.findings.len())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .init();
    let args = Args::parse()?;
    if args.cmd == "control" {
        if args.has("describe") {
            println!("{}", control::describe());
            return Ok(());
        }
        args.get("config")
            .context("control requires --config <private config>")?;
        let cfg = control_config(&args, read_config)?;
        let capture = Path::new(args.get("capture").context("control requires --capture")?);
        let deadline_ms = args.get("deadline-ms").unwrap_or("570000").parse()?;
        return control::run(cfg, capture, deadline_ms).await;
    }
    let kind: Kind = args.get("scenario").unwrap_or("full").parse()?;
    match args.cmd.as_str() {
        "run" => {
            let cfg = bot_config(&args)?;
            let out = args.get("out").map(PathBuf::from);
            let o = run_one(kind, &cfg, out.as_deref(), "run").await?;
            if !o.ok() {
                bail!("scenario failed: {}", o.error.unwrap_or_default());
            }
        }
        "parity" => {
            let base = bot_config(&args)?;
            let dir = PathBuf::from(args.get("out-dir").unwrap_or("."));
            std::fs::create_dir_all(&dir)?;
            let la = args.get("a-label").unwrap_or("cs").to_string();
            let lb = args.get("b-label").unwrap_or("rs").to_string();
            let scen = args.get("scenario").unwrap_or("full");
            // `--rounds 2` runs the scenario again with the same account: the second round
            // covers the "existing character, fresh session" path.
            let rounds: usize = args.get("rounds").unwrap_or("1").parse()?;
            let masks = load_masks(&args)?;
            let mut total = 0;
            for round in 1..=rounds {
                let mut paths = Vec::new();
                for (label, addr) in [(&la, args.get("a")), (&lb, args.get("b"))] {
                    let mut cfg = base.clone();
                    cfg.login = addr
                        .context("--a and --b login addresses are required")?
                        .to_string();
                    let name = if rounds > 1 {
                        format!("{scen}-r{round}-{label}.jsonl")
                    } else {
                        format!("{scen}-{label}.jsonl")
                    };
                    let p = dir.join(name);
                    let o = run_one(kind, &cfg, Some(&p), label).await?;
                    if !o.ok() {
                        println!("[{label}] scenario failed: {}", o.error.unwrap_or_default());
                    }
                    paths.push(p);
                }
                println!("--- round {round}");
                total += diff_files(&paths[0], &paths[1], &masks, &la, &lb)?;
            }
            if total > 0 {
                std::process::exit(2);
            }
        }
        "diff" => {
            let a = PathBuf::from(args.get("a").context("--a capture")?);
            let b = PathBuf::from(args.get("b").context("--b capture")?);
            let n = diff_files(&a, &b, &load_masks(&args)?, "a", "b")?;
            if n > 0 {
                std::process::exit(2);
            }
        }
        "load" => {
            let cfg = bot_config(&args)?;
            let n: usize = args.get("bots").unwrap_or("50").parse()?;
            let prefix = args.get("prefix").unwrap_or("load");
            let ramp = Duration::from_millis(args.get("ramp-ms").unwrap_or("20").parse()?);
            let kind: Kind = args.get("scenario").unwrap_or("load").parse()?;
            let r = load::run(kind, &cfg, prefix, n, ramp).await;
            println!("{}", r.render());
            if r.ok != r.bots {
                std::process::exit(2);
            }
        }
        "ddos" => {
            let cfg = DdosConfig {
                login: args.get("login").unwrap_or("127.0.0.1:1237").to_string(),
                game: args.get("game").map(str::to_string),
                stream: args.get("stream").map(str::to_string),
                health: args.get("health").map(str::to_string),
                count: args.get("count").unwrap_or("40").parse()?,
                wait_secs: args.get("wait-secs").unwrap_or("3").parse()?,
            };
            let auth = ddos_auth_config(&args, &cfg.login, 'h')?;
            let burst = ddos_auth_config(&args, &cfg.login, 'r')?;
            let mut report = ddos::run(&cfg).await;
            if let Some(burst) = burst {
                report.results.push(ddos::probe_request_burst(&burst).await);
            }
            if let Some(auth) = auth {
                report.results.push(ddos::probe_honest_login(&auth).await);
            }
            println!("{}", report.render());
            if !report.all_passed() {
                std::process::exit(2);
            }
        }
        "verify" => {
            let suite = PathBuf::from(args.get("suite").context("--suite <file.vtest>")?);
            if args.has("list-bots") {
                verify::print_bots(&suite)?;
                return Ok(());
            }
            let login = args.get("login").unwrap_or("127.0.0.1:1237");
            let password = args
                .get("password")
                .map(str::to_string)
                .or_else(|| std::env::var("AAEMU_VERIFY_PASSWORD").ok())
                .unwrap_or_else(|| "testpass".into());
            let report = verify::run(&suite, login, &password).await?;
            if !report.passed {
                std::process::exit(1);
            }
        }
        _ => {
            println!(
                "usage: aaemu-testclient run|parity|diff|load|ddos|verify [--flags]; see the crate docs"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod control_config_tests {
    use super::*;

    #[test]
    fn numeric_password_never_reaches_any_user_visible_error_format() {
        const SECRET: &str = "782643915027481";
        let args = Args {
            cmd: "control".into(),
            flags: HashMap::from([("config".into(), "private.json".into())]),
        };
        let text = format!(
            r#"{{"login":"127.0.0.1:1","user":"owner","character":"Owner","password":{SECRET}}}"#
        );
        let error = control_config(&args, |_| Ok(text)).unwrap_err();
        for visible in [
            format!("{error}"),
            format!("{error:#}"),
            format!("{error:?}"),
        ] {
            assert!(visible.contains("invalid control config"));
            assert!(!visible.contains(SECRET));
        }
        assert_eq!(error.chain().count(), 1);
        // File/parse/flag errors are also scrubbed rather than attached as causes.
        let error = control_config(&args, |_| anyhow::bail!("private cause {SECRET}")).unwrap_err();
        assert!(!format!("{error:?}").contains(SECRET));
        assert_eq!(error.chain().count(), 1);
    }
}

#[cfg(test)]
mod ddos_auth_tests {
    use super::*;

    #[test]
    fn honest_login_is_opt_in() {
        let args = Args {
            cmd: "ddos".into(),
            flags: HashMap::new(),
        };
        assert!(ddos_auth_config(&args, "login:1237", 'h')
            .unwrap()
            .is_none());
    }

    #[test]
    fn honest_login_config_uses_separate_account_and_defaults() {
        let args = Args {
            cmd: "ddos".into(),
            flags: HashMap::from([("auth-user".into(), "TestBot".into())]),
        };
        let cfg = ddos_auth_config(&args, "login:1237", 'h').unwrap().unwrap();
        assert_eq!(cfg.login, "login:1237");
        assert_eq!(cfg.user, "TestBoth");
        assert_eq!(cfg.character, "TestBoth");
        assert_eq!(cfg.password, "testpass");
    }

    #[test]
    fn honest_login_config_accepts_overrides_and_checks_account_length() {
        let mut args = Args {
            cmd: "ddos".into(),
            flags: HashMap::from([
                ("auth-user".into(), "a".repeat(31)),
                ("auth-character".into(), "HealthBot".into()),
                ("auth-password".into(), "custom".into()),
            ]),
        };
        let cfg = ddos_auth_config(&args, "login:1237", 'h').unwrap().unwrap();
        assert_eq!(cfg.user.len(), 32);
        assert_eq!(cfg.character, "HealthBot");
        assert_eq!(cfg.password, "custom");

        args.flags.insert("auth-user".into(), "a".repeat(32));
        assert!(ddos_auth_config(&args, "login:1237", 'h').is_err());

        args.flags.insert("auth-user".into(), "bad-name".into());
        assert!(ddos_auth_config(&args, "login:1237", 'h').is_err());
    }
}
