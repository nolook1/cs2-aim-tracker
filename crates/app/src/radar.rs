//! The game's radar (overview) images and their world coordinates.
//!
//! Looked up in this order:
//! 1. `<config dir>/cs2-aim-tracker/radars/<map>.png` + `<map>.txt` (your own files),
//! 2. the download cache,
//! 3. downloaded once from a public copy of the CS2 overview files.
//!
//! The `.txt` is the game's own overview file (`pos_x`, `pos_y`, `scale`, and
//! `verticalsections` for maps with two levels such as Nuke and Vertigo).

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};

/// Public copy of the radar PNGs and overview files extracted from CS2.
const SOURCE: &str = "https://raw.githubusercontent.com/2mlml/cs2-radar-images/master";

/// One radar image, and the heights it covers.
pub struct Level {
    /// "default", "lower", ...
    pub name: String,
    pub min_z: f32,
    pub max_z: f32,
    pub image: image::RgbaImage,
}

pub struct Radar {
    /// World X of the image's left edge.
    pub pos_x: f32,
    /// World Y of the image's top edge.
    pub pos_y: f32,
    /// World units per image pixel.
    pub scale: f32,
    /// Main level first.
    pub levels: Vec<Level>,
}

pub fn load(map: &str) -> Result<Radar> {
    if map.is_empty() || !map.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        bail!("unknown map name");
    }
    let own = crate::storage::app_dir(dirs::config_dir()).join("radars");
    let cache = crate::storage::app_dir(dirs::cache_dir()).join("radars");

    let (txt, dir) = if own.join(format!("{map}.txt")).exists() {
        (std::fs::read_to_string(own.join(format!("{map}.txt")))?, own)
    } else {
        let txt = fetch_text(&cache, &format!("{map}.txt"))?;
        (txt, cache)
    };
    let ov = parse_overview(&txt)?;

    let mut levels = Vec::new();
    for (name, min_z, max_z) in ov.sections {
        let file = if name == "default" {
            format!("{map}.png")
        } else {
            format!("{map}_{name}.png")
        };
        let bytes = fetch_bytes(&dir, &file)?;
        let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
            .with_context(|| format!("couldn't read {file}"))?
            .into_rgba8();
        levels.push(Level {
            name,
            min_z,
            max_z,
            image,
        });
    }
    Ok(Radar {
        pos_x: ov.pos_x,
        pos_y: ov.pos_y,
        scale: ov.scale,
        levels,
    })
}

fn fetch_text(dir: &Path, file: &str) -> Result<String> {
    String::from_utf8(fetch_bytes(dir, file)?).context("overview file isn't text")
}

/// Reads `dir/file`, downloading it into `dir` first if it isn't there.
fn fetch_bytes(dir: &Path, file: &str) -> Result<Vec<u8>> {
    let path: PathBuf = dir.join(file);
    if let Ok(b) = std::fs::read(&path) {
        return Ok(b);
    }
    let url = format!("{SOURCE}/{file}");
    let mut resp = ureq::get(&url)
        .config()
        .http_status_as_error(false)
        .build()
        .call()
        .context("couldn't download the radar image")?;
    match resp.status().as_u16() {
        200 => {}
        404 => bail!("no radar image available for this map"),
        s => bail!("radar download failed (HTTP {s})"),
    }
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(32 * 1024 * 1024)
        .read_to_vec()
        .context("radar download was cut off")?;
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(&path, &bytes);
    Ok(bytes)
}

struct Overview {
    pos_x: f32,
    pos_y: f32,
    scale: f32,
    /// (name, min z, max z); "default" first.
    sections: Vec<(String, f32, f32)>,
}

/// Parses the game's KeyValues overview file. Only the fields we need.
fn parse_overview(txt: &str) -> Result<Overview> {
    // Tokens: quoted strings, bare words and braces; `//` comments dropped.
    let mut tokens: Vec<String> = Vec::new();
    for line in txt.lines() {
        let mut chars = line.chars().peekable();
        while let Some(&ch) = chars.peek() {
            match ch {
                '"' => {
                    chars.next();
                    tokens.push(chars.by_ref().take_while(|&c| c != '"').collect());
                }
                '{' | '}' => {
                    tokens.push(ch.to_string());
                    chars.next();
                }
                '/' => {
                    let mut ahead = chars.clone();
                    ahead.next();
                    if ahead.peek() == Some(&'/') {
                        break;
                    }
                    chars.next();
                }
                c if c.is_whitespace() => {
                    chars.next();
                }
                _ => {
                    let mut word = String::new();
                    while let Some(&c) = chars.peek() {
                        if c.is_whitespace() || c == '"' || c == '{' || c == '}' {
                            break;
                        }
                        word.push(c);
                        chars.next();
                    }
                    tokens.push(word);
                }
            }
        }
    }

    let value = |key: &str| -> Option<f32> {
        tokens
            .windows(2)
            .find(|w| w[0].eq_ignore_ascii_case(key))
            .and_then(|w| w[1].trim().parse().ok())
    };
    let pos_x = value("pos_x").ok_or_else(|| anyhow!("overview has no pos_x"))?;
    let pos_y = value("pos_y").ok_or_else(|| anyhow!("overview has no pos_y"))?;
    let scale = value("scale").filter(|s| *s > 0.0).ok_or_else(|| anyhow!("overview has no scale"))?;

    let mut sections = Vec::new();
    if let Some(start) = tokens.iter().position(|t| t.eq_ignore_ascii_case("verticalsections")) {
        // verticalsections { name { AltitudeMax x AltitudeMin y } ... }
        let mut i = start + 2;
        while i + 1 < tokens.len() && tokens[i] != "}" {
            let name = tokens[i].to_lowercase();
            let (mut lo, mut hi) = (f32::MIN, f32::MAX);
            let mut j = i + 2;
            while j + 1 < tokens.len() && tokens[j] != "}" {
                let v: Option<f32> = tokens[j + 1].parse().ok();
                match tokens[j].to_lowercase().as_str() {
                    "altitudemax" => hi = v.unwrap_or(hi),
                    "altitudemin" => lo = v.unwrap_or(lo),
                    _ => {}
                }
                j += 2;
            }
            sections.push((name, lo, hi));
            i = j + 1;
        }
    }
    if !sections.iter().any(|s| s.0 == "default") {
        sections.insert(0, ("default".into(), f32::MIN, f32::MAX));
    }
    sections.sort_by_key(|s| s.0 != "default");
    Ok(Overview {
        pos_x,
        pos_y,
        scale,
        sections,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_single_level() {
        let o = parse_overview(
            r#""de_mirage"
{
	"material"	"overviews/de_mirage"	// texture file
	"pos_x"		"-3230"	// X coordinate,
	"pos_y"		"1713"
	"scale"		"5.00" 	// scale
}"#,
        )
        .unwrap();
        assert_eq!((o.pos_x, o.pos_y, o.scale), (-3230.0, 1713.0, 5.0));
        assert_eq!(o.sections.len(), 1);
    }

    #[test]
    fn parses_levels() {
        let o = parse_overview(
            r#""de_nuke"
{
	"pos_x"		"-3453"	// upper left world coordinate
	"pos_y"		"2887"
	"scale"		"7"
	"verticalsections"
	{
		"default" // use the primary radar image
		{
			"AltitudeMax" "10000"
			"AltitudeMin" "-495"
		}
		"lower"
		{
			"AltitudeMax" "-495"
			"AltitudeMin" "-10000"
		}
	}
	"CTSpawn_x"	"0.82"
}"#,
        )
        .unwrap();
        assert_eq!(o.sections.len(), 2);
        assert_eq!(o.sections[0], ("default".into(), -495.0, 10000.0));
        assert_eq!(o.sections[1], ("lower".into(), -10000.0, -495.0));
    }
}
