//! Milestone probe: pairs with a real Aeri, and prints what it says. Not part of the product.
use prismbridge::aeri::{link, wire::In};
#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let at = "127.0.0.1:26541".parse()?;
    let file = std::path::PathBuf::from(std::env::var("XDG_RUNTIME_DIR")?).join("prismbridge-probe.json");
    let id = "00112233aabbccdd";
    if let Some(code) = args.first().filter(|a| a.len() == 6) {
        let p = link::pair(at, id, "Prism (bridge test)", code).await?;
        std::fs::write(&file, serde_json::to_vec(&p)?)?;
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        println!("PAIRED with {} ({})", p.name, p.id);
    }
    let p: link::Paired = serde_json::from_slice(&std::fs::read(&file)?)?;
    let mut s = link::open(at, id, "Prism (bridge test)", &p).await?;
    println!("SESSION aeri {} caps {:?}", s.version, s.caps);
    let end = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
    while let Ok(Ok(m)) = tokio::time::timeout_at(end, s.ear.hear()).await {
        match m {
            In::State(p, cmd) => println!("STATE cmd={cmd} playing={} pos={} dur={} index={}/{} title={:?}", p.playing, p.pos_ms, p.dur_ms, p.index, p.count, p.track.map(|t| t.title)),
            m => println!("{:.200}", format!("{m:?}")),
        }
    }
    Ok(())
}
