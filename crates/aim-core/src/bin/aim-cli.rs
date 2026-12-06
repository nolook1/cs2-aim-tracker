//! Debug tool: `aim-cli <demo.dem> [steam_id]` prints aim stats as text.

use aim_core::insights::pretty_weapon;
use aim_core::*;

fn pct(r: &Ratio) -> String {
    match r.pct() {
        Some(p) => format!("{p:5.1}% ({}/{})", r.hits, r.total),
        None => "   -".into(),
    }
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("usage: aim-cli <demo.dem> [steam_id]"))?;
    let only: Option<u64> = args.next().map(|s| s.parse()).transpose()?;

    let start = std::time::Instant::now();
    let data = parse_demo_file(&path)?;
    eprintln!(
        "parsed {} in {:.1?}: map {}, {:.0} tick, {} players, {} shots, {} hits, {} kills",
        path,
        start.elapsed(),
        data.map,
        data.tick_rate,
        data.players.len(),
        data.shots.len(),
        data.hits.len(),
        data.kills.len()
    );

    eprintln!("score: {:?}", data.score);
    for p in &data.players {
        eprintln!("  {:?} {}", p.team, p.name);
    }

    for p in analyze_match(&data) {
        if only.is_some_and(|id| id != p.steam_id) {
            continue;
        }
        let o = &p.overall;
        println!("\n== {} ({}) ==", p.name, p.steam_id);
        println!("  accuracy        {}", pct(&o.accuracy));
        println!("  headshot kills  {}", pct(&o.headshot_kills));
        println!("  head hits       {}", pct(&o.headshot_hits));
        println!("  first bullet    {}", pct(&o.first_bullet));
        let spray: Vec<String> = o
            .spray
            .iter()
            .map(|r| r.pct().map_or("-".into(), |p| format!("{p:.0}")))
            .collect();
        println!("  spray by bullet {}", spray.join(" "));
        for (w, c) in p.weapons_by_usage().into_iter().take(4) {
            println!(
                "  {:<14}  acc {}  fb {}",
                pretty_weapon(w),
                pct(&c.accuracy),
                pct(&c.first_bullet)
            );
        }
        for i in insights(&p) {
            println!("  [{:?}] {} - {}", i.kind, i.title, i.detail);
        }
    }
    Ok(())
}
