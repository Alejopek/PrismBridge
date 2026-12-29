//! The command line: it asks the running bridge, and says what came of it.

use std::io::{BufRead, IsTerminal, Write};

use anyhow::{Context, bail};
use serde_json::{Value, json};

use crate::config;
use crate::ipc::{Request, Wire};
use crate::model::Side;

const HELP: &str = "\
Moves music between Prism Music on Android and Aeri on this computer.

Usage: prismbridge <command>

  pair aeri [CODE]           pair with Aeri, by the code it shows
  pair phone [ADDRESS]       pair with Prism on a phone, by the code it shows
  pair phone --live          the same by a code shown here, so that each device also
                             sees and controls what the other plays
  unpair aeri | PHONE        forget a pairing
  devices                    what is paired, and what is there
  use PHONE                  the phone to use, if there are several

  transfer [phone|desktop]   move the music, by default to where it isn't
  play | pause | toggle | next | previous
  seek SECONDS               to a place, or by a step: +10, -10
  volume PERCENT             to a level, or by a step: +5, -5
  shuffle | repeat off|all|one
      --on phone|desktop     where, by default on the device that is playing

  status [--json] [--watch]  what plays where
  doctor                     look for what keeps things from working
  logs [-f]                  the bridge's log
  daemon                     run the bridge (systemd does)
  version | help
";

fn side(s: &str) -> anyhow::Result<Side> {
    match s {
        "phone" => Ok(Side::Phone),
        "desktop" | "computer" | "aeri" => Ok(Side::Desktop),
        _ => bail!("{s} is neither phone nor desktop"),
    }
}

pub async fn run(args: Vec<String>) -> anyhow::Result<()> {
    let mut words: Vec<&str> = Vec::new();
    let (mut on, mut live, mut as_json, mut watch, mut follow) = (None, false, false, false, false);
    let mut rest = args.iter().map(String::as_str);
    while let Some(a) = rest.next() {
        match a {
            "--on" => on = Some(side(rest.next().context("--on needs phone or desktop")?)?),
            "--live" => live = true,
            "--json" => as_json = true,
            "--watch" => watch = true,
            "-f" | "--follow" => follow = true,
            "-h" | "--help" => words = vec!["help"],
            "-V" | "--version" => words = vec!["version"],
            // Not a step back like -10.
            a if a.starts_with('-') && a[1..].parse::<f64>().is_err() => bail!("there is no option {a}. See `prismbridge help`"),
            a => words.push(a),
        }
    }
    match words[..] {
        [] | ["help"] => print!("{HELP}"),
        ["version"] => println!("prismbridge {}", env!("CARGO_PKG_VERSION")),
        ["daemon"] => crate::daemon::run(config::load()?).await?,
        ["logs"] => {
            let mut c = std::process::Command::new("journalctl");
            c.args(["--user", "--unit=prismbridge", "--lines=200", "--output=short"]);
            if follow {
                c.arg("--follow");
            }
            c.status().context("journalctl can't be run")?;
        }
        ["status"] if watch => {
            let mut w = Wire::connect().await?;
            w.say(&Request::Watch).await?;
            while let Some(s) = w.hear::<Value>().await? {
                if as_json { println!("{s}") } else { println!("{}\n", status(&s)) }
            }
        }
        ["status"] => {
            let s = ask(&Request::Status).await?;
            println!("{}", if as_json { s.to_string() } else { status(&s) });
        }
        ["devices"] => devices(&ask(&Request::Status).await?),
        ["doctor"] => doctor().await?,
        ["pair", "aeri"] => {
            eprintln!("In Aeri, open Settings › Connections › Aeri on your phone, and choose to pair a phone.");
            pair_aeri(typed("Aeri's code: ")?).await?;
        }
        ["pair", "aeri", code] => pair_aeri(code.to_owned()).await?,
        ["pair", "phone"] if live => pair_live().await?,
        ["pair", "phone"] => pair_phone(None).await?,
        ["pair", "phone", address] if !live => pair_phone(Some(address.to_owned())).await?,
        ["unpair", what] => {
            let s = ask(&Request::Unpair { what: what.to_owned() }).await?;
            println!("{} is forgotten here. It may still list this bridge: remove it there too.", text(&s["name"]));
        }
        ["use", phone] => println!("Using {}.", text(&ask(&Request::Use { phone: phone.to_owned() }).await?["name"])),
        ["transfer"] => moved(&ask(&Request::Transfer { to: on }).await?),
        ["transfer", to] => moved(&ask(&Request::Transfer { to: Some(side(to)?) }).await?),
        ["play" | "pause" | "toggle" | "next" | "previous" | "shuffle"] => press(words[0], None, on).await?,
        ["seek" | "volume" | "repeat", value] => press(words[0], Some(value.to_owned()), on).await?,
        _ => bail!("that isn't a command. See `prismbridge help`"),
    }
    Ok(())
}

async fn ask(r: &Request) -> anyhow::Result<Value> {
    let mut w = Wire::connect().await?;
    w.say(r).await?;
    settled(w.hear().await?)
}

/// The answer, if what was asked was done.
fn settled(answer: Option<Value>) -> anyhow::Result<Value> {
    let v = answer.context("the bridge hung up")?;
    if v["ok"] == false { bail!("{}", text(&v["error"])) } else { Ok(v) }
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("?")
}

async fn press(command: &str, value: Option<String>, on: Option<Side>) -> anyhow::Result<()> {
    ask(&Request::Press { command: command.to_owned(), value, on }).await.map(drop)
}

fn moved(s: &Value) {
    println!(
        "{} {} on the {} ({} songs).",
        text(&s["title"]),
        if s["playing"] == true { "plays" } else { "waits, paused," },
        text(&s["to"]),
        s["songs"]
    );
}

fn typed(prompt: &str) -> anyhow::Result<String> {
    if std::io::stdin().is_terminal() {
        eprint!("{prompt}");
        std::io::stderr().flush()?;
    }
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

async fn pair_aeri(code: String) -> anyhow::Result<()> {
    let s = ask(&Request::PairAeri { code }).await?;
    println!("Paired with Aeri on {}.", text(&s["name"]));
    Ok(())
}

async fn pair_phone(address: Option<String>) -> anyhow::Result<()> {
    let mut w = Wire::connect().await?;
    eprintln!("Looking for the phone. In Prism, Settings › Speakers & TVs › \"Available for handoff\" has to be on.");
    w.say(&Request::PairPhone { address, live: false }).await?;
    let mut answer = settled(w.hear().await?)?;
    if answer["event"] == "code-wanted" {
        w.say(&Request::Code { code: typed("The code the phone shows: ")? }).await?;
        answer = settled(w.hear().await?)?;
    }
    println!("Paired with {}. For each device to see and control the other too: `prismbridge pair phone --live`", text(&answer["name"]));
    Ok(())
}

async fn pair_live() -> anyhow::Result<()> {
    let mut w = Wire::connect().await?;
    eprintln!(
        "This uses the link Prism has for syncing with a computer. The bridge takes nothing of your\n\
         library and gives nothing back, so Prism will say that it couldn't sync. That\n\
         is as it should be. Don't send it your sign-in.\n"
    );
    w.say(&Request::PairPhone { address: None, live: true }).await?;
    loop {
        let s = settled(w.hear().await?)?;
        if s["event"] == "code" {
            println!(
                "In Prism, open Settings › Speakers & TVs › Pair a device, choose \"Type the code instead\", and enter:\n\n    address  {}\n    code     {}\n",
                text(&s["address"]),
                text(&s["code"])
            );
            continue;
        }
        println!("Paired with {}.", text(&s["name"]));
        if s["live"] == true {
            println!(
                "To see this computer's music there, also switch on Settings › Speakers & TVs › \"Show what plays on your other device\"."
            );
        } else {
            println!("But not for syncing, so without the live view. Use Settings › Speakers & TVs › Pair a device on the phone for that.");
        }
        return Ok(());
    }
}

fn time(ms: &Value) -> String {
    let s = ms.as_u64().unwrap_or(0) / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

fn song(p: &Value) -> String {
    if p["title"].is_null() {
        return "nothing".to_owned();
    }
    let by = p["artist"].as_str().filter(|a| !a.is_empty()).map(|a| format!(" by {a}")).unwrap_or_default();
    let state = if p["playing"] == true { "playing" } else { "paused" };
    format!("{}{by} ({state}, {} of {})", text(&p["title"]), time(&p["position"]), time(&p["duration"]))
}

fn status(s: &Value) -> String {
    let aeri = match text(&s["aeri"]["state"]) {
        "connected" if s["aeri"]["shows_phone"] == true => "shows the phone".to_owned(),
        "connected" => song(&s["aeri"]["playing"]),
        "unpaired" => "not paired (`prismbridge pair aeri`)".to_owned(),
        _ => format!("away: {}", text(&s["aeri"]["detail"])),
    };
    let phone = match &s["phone"] {
        Value::Null => "not paired (`prismbridge pair phone`)".to_owned(),
        p => {
            let there = p["connected"] == true || !p["playing"].is_null();
            let what = if there {
                song(&p["playing"])
            } else if p["near"] == true {
                "there".to_owned()
            } else {
                "away".to_owned()
            };
            format!("{}: {what}", text(&p["name"]))
        }
    };
    format!("Desktop  {aeri}\nPhone    {phone}")
}

fn devices(s: &Value) {
    let aeri = match text(&s["aeri"]["state"]) {
        "connected" => format!("connected, version {}", text(&s["aeri"]["detail"])),
        state => state.to_owned(),
    };
    println!("Aeri: {aeri}");
    for (i, p) in s["phones"].as_array().into_iter().flatten().enumerate() {
        let what = [
            if i == 0 { "in use" } else { "" },
            if p["near"] == true { "near" } else { "away" },
            if p["live"] == true { "live view" } else { "handoff only" },
        ];
        println!(
            "{}: {} [{}]",
            text(&p["name"]),
            what.into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(", "),
            text(&p["id"])
        );
    }
    for p in s["unpaired"].as_array().into_iter().flatten() {
        println!("{}: not paired, `prismbridge pair phone {}`", text(&p["name"]), text(&p["address"]));
    }
}

/// How things are once the phone had the time to answer: it's only followed while somebody looks.
async fn looked() -> anyhow::Result<Value> {
    let mut w = Wire::connect().await?;
    w.say(&Request::Watch).await?;
    let mut s = settled(w.hear().await?)?;
    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(4);
    while s["phone"]["live"] == true && s["phone"]["connected"] == false {
        let Ok(next) = tokio::time::timeout_at(until, w.hear()).await else { break };
        s = settled(next?)?;
    }
    Ok(s)
}

/// Looks at one thing after another, and says how to put right what isn't.
async fn doctor() -> anyhow::Result<()> {
    let mut bad = 0;
    let mut check = |ok: bool, good: &str, wrong: &str| {
        println!("{} {}", if ok { "ok  " } else { "FAIL" }, if ok { good } else { wrong });
        bad += usize::from(!ok);
    };
    match config::load() {
        Ok(_) => check(true, "the settings can be read", ""),
        Err(e) => check(false, "", &format!("{e:#}")),
    }
    let s = match looked().await {
        Ok(s) => s,
        Err(e) => {
            check(false, "", &format!("{e:#}"));
            json!(null)
        }
    };
    if s.is_object() {
        check(true, &format!("the bridge runs, version {}", text(&s["version"])), "");
        let only = config::load().map(|c| c.interfaces).unwrap_or_default();
        let a = crate::discovery::addresses(&only);
        check(
            !a.is_empty(),
            &format!("this computer's address is {}", a.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")),
            "this computer has no address in a home network",
        );
        match text(&s["aeri"]["state"]) {
            "connected" => check(true, &format!("connected to Aeri {}", text(&s["aeri"]["detail"])), ""),
            "unpaired" => check(false, "", "Aeri isn't paired: `prismbridge pair aeri`"),
            _ => check(false, "", text(&s["aeri"]["detail"])),
        }
        let p = &s["phone"];
        check(!p.is_null(), &format!("paired with {}", text(&p["name"])), "no phone is paired: `prismbridge pair phone`");
        if !p.is_null() {
            check(
                p["near"] == true,
                "the phone is announced on the network",
                "the phone isn't announced on the network. In Prism, switch on Settings › Speakers & TVs › \"Available for handoff\", on the same Wi-Fi. Some routers keep devices apart (\"client isolation\"): then set `phone` in config.toml",
            );
            if p["live"] == true {
                check(
                    p["connected"] == true,
                    "the live view answers",
                    "the live view doesn't answer. In Prism, switch on Settings › Speakers & TVs › \"Show what plays on your other device\". It rests while Prism is closed",
                );
            }
            println!("     a firewall has to let TCP {} and {} in, and UDP 5353 both ways", s["ports"]["handoff"], s["ports"]["live"]);
        }
    }
    if bad > 0 { bail!("{bad} to put right") } else { Ok(()) }
}
