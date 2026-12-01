//! Port of src/work/world/dimensions.js: dimensions as data (names, height limits, bedrock, the 1:8 scale) and the RANGE an operator
//! designates in one of them. Pure.

use crate::work::jobs::blueprint::json_str;
use crate::work::js;

pub const COORD: f64 = 29_999_000.0;

/// A dimension's profile (`profile(name, learned)`).
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    pub rcon: String,
    pub known: bool,
    pub min_y: i32,
    pub max_y: i32,
    /// the band a job may be given
    pub work: [i32; 2],
    /// bedrock layers [from, to]
    pub bedrock_lo: Option<[i32; 2]>,
    pub bedrock_hi: Option<[i32; 2]>,
    /// no floor in places: Some(true) the End, None unknown
    pub void_below: Option<bool>,
    pub scale: i32,
    pub ceiling: bool,
    /// `learned`: true when the login packet's limits replaced the profile's (absent in JS = false)
    pub learned: bool,
}

fn vanilla(n: &str) -> Option<Profile> {
    let p =
        |name: &str, rcon: &str, min_y, max_y, work, lo, hi, void_below, scale, ceiling| Profile {
            name: name.into(),
            rcon: rcon.into(),
            known: true,
            min_y,
            max_y,
            work,
            bedrock_lo: lo,
            bedrock_hi: hi,
            void_below: Some(void_below),
            scale,
            ceiling,
            learned: false,
        };
    Some(match n {
        "overworld" => p(
            "overworld",
            "minecraft:overworld",
            -64,
            319,
            [-59, 319],
            Some([-64, -60]),
            None,
            false,
            1,
            false,
        ),
        "nether" => p(
            "nether",
            "minecraft:the_nether",
            0,
            255,
            [5, 122],
            Some([0, 4]),
            Some([123, 127]),
            false,
            8,
            true,
        ),
        "end" => p(
            "end",
            "minecraft:the_end",
            0,
            255,
            [0, 255],
            None,
            None,
            true,
            1,
            false,
        ),
        _ => return None,
    })
}

/// `canon(name)`: overworld, nether, end, or the full id of any other dimension; None when it is none (or `name` is undefined/null).
pub fn canon(name: Option<&str>) -> Option<String> {
    let name = name?;
    let low = js::trim(name).to_lowercase();
    let s = low.strip_prefix("minecraft:").unwrap_or(&low);
    match s {
        "overworld" => return Some("overworld".into()),
        "nether" | "the_nether" => return Some("nether".into()),
        "end" | "the_end" => return Some("end".into()),
        _ => {}
    }
    // ID = /^[a-z0-9_.-]{1,32}:[a-z0-9_./-]{1,64}$/, then no empty, '.' or '..' segment between ':' and '/'
    let (a, b) = s.split_once(':')?;
    let ca =
        |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'.' | b'-');
    let ok = (1..=32).contains(&a.len())
        && (1..=64).contains(&b.len())
        && a.bytes().all(ca)
        && b.bytes().all(|c| ca(c) || c == b'/');
    if !ok
        || s.split([':', '/'])
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
        return None;
    }
    Some(s.to_string())
}

/// `isDim(name)`.
pub fn is_dim(name: Option<&str>) -> bool {
    canon(name).is_some()
}

/// `need(name)`: `canon` or the operator's sentence. `shown`: `String(name)` (for undefined / null: "undefined" / "null").
pub fn need(name: Option<&str>, shown: &str) -> Result<String, String> {
    canon(name).ok_or_else(|| {
        format!(
            "dim: overworld, nether, end, or a dimension id such as twilightforest:twilight_forest (got {})",
            json_str(&shown.chars().take(40).collect::<String>())
        )
    })
}
fn need_s(name: &str) -> Result<String, String> {
    need(Some(name), name)
}

/// `rconId(name)`.
pub fn rcon_id(name: &str) -> Result<String, String> {
    let n = need_s(name)?;
    Ok(vanilla(&n).map(|p| p.rcon).unwrap_or(n))
}

/// What a bot's login packet says of a dimension: `{minY, height}` (numbers as JS has them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Learned {
    pub min_y: f64,
    pub height: f64,
}

fn is_int(v: f64) -> bool {
    v.is_finite() && v.fract() == 0.0
}

/// `profile(name, learned)`.
pub fn profile(name: &str, learned: Option<Learned>) -> Result<Profile, String> {
    let n = need_s(name)?;
    let l = learned
        .filter(|l| {
            is_int(l.min_y)
                && is_int(l.height)
                && l.height >= 16.0
                && l.height <= 4064.0
                && l.min_y.abs() < 1e9
        })
        .map(|l| (l.min_y as i32, (l.min_y + l.height - 1.0) as i32));
    if let Some(mut base) = vanilla(&n) {
        if let Some((lo, hi)) = l {
            if lo != base.min_y || hi != base.max_y {
                base.work = [lo.max(base.work[0]), hi.min(base.work[1])];
                base.min_y = lo;
                base.max_y = hi;
                base.learned = true;
            }
        }
        return Ok(base);
    }
    let (min_y, max_y) = l.unwrap_or((0, 255));
    Ok(Profile {
        name: n.clone(),
        rcon: n,
        known: false,
        min_y,
        max_y,
        work: [min_y, max_y],
        bedrock_lo: None,
        bedrock_hi: None,
        void_below: None,
        scale: 1,
        ceiling: false,
        learned: l.is_some(),
    })
}

/// A designated range `{dim, x0, z0, x1, z1, y0, y1, warnings}`.
#[derive(Clone, Debug, PartialEq)]
pub struct Range {
    pub dim: String,
    pub x0: i32,
    pub z0: i32,
    pub x1: i32,
    pub z1: i32,
    pub y0: i32,
    pub y1: i32,
    pub warnings: Vec<String>,
}

/// The operator's request: numbers as given (None = undefined; a value that is not a number is NaN), the dimension (None = undefined,
/// Some(None) = null).
#[derive(Clone, Debug, Default)]
pub struct RangeSpec {
    pub dim: Option<Option<String>>,
    pub x0: Option<f64>,
    pub x1: Option<f64>,
    pub z0: Option<f64>,
    pub z1: Option<f64>,
    pub y0: Option<f64>,
    pub y1: Option<f64>,
}

fn int(v: Option<f64>, what: &str) -> Result<i32, String> {
    match v {
        Some(x) if is_int(x) && x.abs() <= COORD => Ok(x as i32),
        _ => Err(format!("{what} must be an integer")),
    }
}

/// `designate(spec, {learned, maxSide, maxVolume})`.
pub fn designate(
    spec: &RangeSpec,
    learned: Option<Learned>,
    max_side: f64,
    max_volume: f64,
) -> Result<Range, String> {
    let dim = match &spec.dim {
        None => "overworld".to_string(),
        Some(None) => need(None, "null")?,
        Some(Some(d)) => need_s(d)?,
    };
    let p = profile(&dim, learned)?;
    let mut warnings = Vec::new();
    let (ax0, ax1) = (int(spec.x0, "x0")?, int(spec.x1, "x1")?);
    let (x0, x1) = (ax0.min(ax1), ax0.max(ax1));
    let (az0, az1) = (int(spec.z0, "z0")?, int(spec.z1, "z1")?);
    let (z0, z1) = (az0.min(az1), az0.max(az1));
    let (y0, y1) = match (spec.y0, spec.y1) {
        (None, None) => (Some(p.work[0] as f64), Some(p.work[1] as f64)),
        (a, b) => (a.or(Some(p.work[0] as f64)), b.or(Some(p.work[1] as f64))),
    };
    let (ay0, ay1) = (int(y0, "y0")?, int(y1, "y1")?);
    let (lo, hi) = (ay0.min(ay1), ay0.max(ay1));
    if lo < p.min_y || hi > p.max_y {
        return Err(format!(
            "y must lie between {} and {} in {dim}{}",
            p.min_y,
            p.max_y,
            if p.known {
                ""
            } else {
                " (a dimension this server has not told us about: the safe limits of the vanilla dimensions)"
            }
        ));
    }
    if (x1 - x0) as f64 >= max_side || (z1 - z0) as f64 >= max_side {
        return Err(format!("at most {} blocks per side", js::num_str(max_side)));
    }
    if (x1 - x0 + 1) as f64 * (z1 - z0 + 1) as f64 * (hi - lo + 1) as f64 > max_volume {
        return Err(format!(
            "more than {} blocks: make it smaller or split it",
            js::num_str(max_volume)
        ));
    }
    for (k, b) in [("lo", p.bedrock_lo), ("hi", p.bedrock_hi)] {
        if let Some(b) = b {
            if lo <= b[1] && hi >= b[0] {
                warnings.push(format!(
                    "the range reaches the {} bedrock layer (y {}..{}): jobs stop above it",
                    if k == "lo" { "lower" } else { "upper" },
                    b[0],
                    b[1]
                ));
            }
        }
    }
    if !p.known && !p.learned {
        warnings.push("the limits of this dimension are a guess until a bot has been in it".into());
    }
    if p.void_below == Some(true) {
        warnings.push(
            "there is no floor in places: work over a gap goes by a bridge (bridge.js)".into(),
        );
    }
    Ok(Range {
        dim,
        x0,
        z0,
        x1,
        z1,
        y0: lo,
        y1: hi,
        warnings,
    })
}

/// `designate` with the defaults (maxSide 1600, maxVolume 1e9).
pub fn designate_default(spec: &RangeSpec, learned: Option<Learned>) -> Result<Range, String> {
    designate(spec, learned, 1600.0, 1_000_000_000.0)
}

/// A point `{dim?, x, y?, z}`.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub dim: Option<String>,
    pub x: f64,
    pub y: Option<f64>,
    pub z: f64,
}

/// `contains(r, p)`.
pub fn contains(r: &Range, p: &Point) -> bool {
    let dim_ok = match &p.dim {
        None => true,
        Some(d) if d.is_empty() => true,
        Some(d) => canon(Some(d)).as_deref() == Some(r.dim.as_str()),
    };
    dim_ok
        && p.x >= r.x0 as f64
        && p.x <= r.x1 as f64
        && p.z >= r.z0 as f64
        && p.z <= r.z1 as f64
        && p.y.is_none_or(|y| y >= r.y0 as f64 && y <= r.y1 as f64)
}

/// `centre(r)`: the middle of a range on its top layer.
pub fn centre(r: &Range) -> (String, i32, i32, i32) {
    (
        r.dim.clone(),
        (r.x0 + r.x1).div_euclid(2),
        r.y1,
        (r.z0 + r.z1).div_euclid(2),
    )
}

/// `convert(p, from, to)`: (x, y, z, dim, exact).
pub fn convert(
    x: f64,
    y: f64,
    z: f64,
    from: &str,
    to: &str,
) -> Result<(f64, f64, f64, String, bool), String> {
    let (a, b) = (need_s(from)?, need_s(to)?);
    if a == b {
        return Ok((x, y, z, b, true));
    }
    if a == "overworld" && b == "nether" {
        return Ok(((x / 8.0).floor(), y, (z / 8.0).floor(), b, true));
    }
    if a == "nether" && b == "overworld" {
        return Ok((x * 8.0, y, z * 8.0, b, true));
    }
    Ok((x, y, z, b, false))
}

/// `checkPoint(p, learned)`: a point inside its dimension's limits.
pub fn check_point(p: &Point, learned: Option<Learned>) -> Result<Profile, String> {
    let pr = profile(p.dim.as_deref().unwrap_or("overworld"), learned)?;
    int(Some(p.x), "x")?;
    int(Some(p.z), "z")?;
    if let Some(y) = p.y {
        int(Some(y), "y")?;
        if y < pr.min_y as f64 || y > pr.max_y as f64 {
            return Err(format!(
                "y {} is outside {} ({}..{})",
                js::num_str(y),
                pr.name,
                pr.min_y,
                pr.max_y
            ));
        }
    }
    Ok(pr)
}
