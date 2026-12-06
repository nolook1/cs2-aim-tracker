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

    eprintln!(
        "score: {:?}, {} rounds, {} frames, {} blinds",
        data.score,
        data.rounds.len(),
        data.frames.len(),
        data.blinds.len()
    );
    eprintln!("{} nades, bomb {:?}", data.nades.len(), data.bomb.iter().take(3).collect::<Vec<_>>());
    for kind in [model::NadeKind::Smoke, model::NadeKind::Fire, model::NadeKind::Flash, model::NadeKind::He] {
        let v: Vec<_> = data.nades.iter().filter(|n| n.kind == kind).collect();
        eprintln!("  {:?}: {} ({} with thrower)", kind, v.len(), v.iter().filter(|n| n.thrower != 0).count());
    }
    for n in data.nades.iter().take(4) {
        eprintln!("  nade {:?}", n);
    }
    if let Some(f) = data.frames.get(data.frames.len() / 2) {
        eprintln!("sample frame {}: {:?}", f.tick, f.players.first());
    }
    for r in data.rounds.iter().take(3) {
        eprintln!("  round {:?}", r);
    }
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
        let a = &p.advanced;
        println!(
            "  placement {:?}° split {:?} | ttd {:?}ms (n={}) | ttk {:?}ms | bullets/kill {:?}",
            a.placement_deg(),
            a.placement_split(),
            a.time_to_damage_ms(),
            a.time_to_damage.count(),
            a.time_to_kill_ms(),
            a.bullets_per_kill()
        );
        println!(
            "  moving 1st {} | still acc {} | moving acc {}",
            pct(&a.moving_first_bullets),
            pct(&a.still_accuracy),
            pct(&a.moving_accuracy)
        );
        println!(
            "  preaim {} | adjust {} | flick {}",
            pct(&a.preaim_accuracy),
            pct(&a.adjust_accuracy),
            pct(&a.flick_accuracy)
        );
        println!(
            "  opening {} | 1v1 {} | range {} / {} / {}",
            pct(&a.opening_duels),
            pct(&a.clutches_1v1),
            pct(&a.range_accuracy[0]),
            pct(&a.range_accuracy[1]),
            pct(&a.range_accuracy[2])
        );
        println!(
            "  flashed {} | hurt {} | air {} | wb {} smoke {} noscope {} blind {} air {}",
            pct(&a.flashed_accuracy),
            pct(&a.hurt_accuracy),
            pct(&a.airborne_accuracy),
            a.wallbang_kills,
            a.smoke_kills,
            a.noscope_kills,
            a.blind_kills,
            a.air_kills
        );
        println!(
            "  deaths covered {} | covered deaths traded {} | trades made {}",
            pct(&a.deaths_covered),
            pct(&a.deaths_traded),
            pct(&a.trades_made)
        );
        let im = &p.impact;
        let u = &p.utility;
        println!(
            "  ADR {:.0} | KAST {} | K/D/A {}/{}/{} | multi {:?} | buys {:?}",
            im.adr().unwrap_or(0.0), pct(&im.kast()), im.kills, im.deaths, im.assists, im.multi_kills,
            im.buys.iter().map(|b| (b.rounds, b.won, b.kills, b.deaths, b.damage)).collect::<Vec<_>>()
        );
        println!(
            "  flashes {} enemies {} ({:.1}s) team {} assists {} | smokes {} he {} ({} dmg) fire {} ({} dmg) | died with nades {} lost {}",
            u.flashes_thrown, u.enemies_flashed, u.enemy_blind_secs, u.teammates_flashed, u.flash_assists,
            u.smokes_thrown, u.he_thrown, u.he_damage, u.fires_thrown, u.fire_damage, pct(&u.died_with_nades), u.nades_lost
        );
        let mut places: Vec<_> = a.deaths_by_place.iter().collect();
        places.sort_by_key(|(_, r)| std::cmp::Reverse(r.total));
        for (place, r) in places.into_iter().take(4) {
            println!("    died at {place}: {} (alone {})", r.total, r.hits);
        }
        for (label, side) in [("T", &p.t_side), ("CT", &p.ct_side)] {
            if let Some(sd) = side {
                println!(
                    "  {label} side: acc {} hs kills {} placement {:?}",
                    pct(&sd.overall.accuracy),
                    pct(&sd.overall.headshot_kills),
                    sd.advanced.placement_deg()
                );
            }
        }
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
