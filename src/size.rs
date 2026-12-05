// ==============================================================
// Name:    size
// Goal:    Turn an OpenAI `size` ("1536x1024") into the aspect ratio
//          and resolution values a provider accepts.
// Exports: Dimensions, parse_size, nearest_aspect_ratio, resolution_for
// ==============================================================

use crate::catalog::ResolutionStep;

/// Width and height in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dimensions {
    pub width: u32,
    pub height: u32,
}

/// Parses "WxH" or "W*H". Returns None for "auto" or anything else.
pub fn parse_size(size: &str) -> Option<Dimensions> {
    let (w, h) = size.trim().split_once(['x', 'X', '*'])?;
    let width = w.trim().parse().ok().filter(|v| *v > 0)?;
    let height = h.trim().parse().ok().filter(|v| *v > 0)?;
    Some(Dimensions { width, height })
}

/// The accepted "a:b" value closest to the size's ratio (on a log
/// scale, so 2:1 and 1:2 are equally far from 1:1). Values that are
/// not ratios, such as "auto", are skipped.
pub fn nearest_aspect_ratio(dims: Dimensions, values: &[String]) -> Option<&str> {
    let target = (dims.width as f64 / dims.height as f64).ln();
    values
        .iter()
        .filter_map(|v| ratio_of(v).map(|r| (v.as_str(), (r.ln() - target).abs())))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(v, _)| v)
}

/// The first step whose `max_side` holds the longest side, or the
/// largest step when the size is bigger than all of them.
pub fn resolution_for(dims: Dimensions, steps: &[ResolutionStep]) -> Option<&str> {
    let side = dims.width.max(dims.height);
    steps
        .iter()
        .find(|s| side <= s.max_side)
        .or_else(|| steps.last())
        .map(|s| s.value.as_str())
}

fn ratio_of(value: &str) -> Option<f64> {
    let (a, b) = value.split_once(':')?;
    let a: f64 = a.trim().parse().ok()?;
    let b: f64 = b.trim().parse().ok()?;
    (a > 0.0 && b > 0.0).then_some(a / b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_common_forms() {
        assert_eq!(
            parse_size("1536x1024"),
            Some(Dimensions {
                width: 1536,
                height: 1024
            })
        );
        assert_eq!(
            parse_size("1024*1792"),
            Some(Dimensions {
                width: 1024,
                height: 1792
            })
        );
        assert_eq!(parse_size("auto"), None);
        assert_eq!(parse_size("0x10"), None);
    }

    #[test]
    fn picks_the_closest_ratio() {
        let list = values(&["auto", "1:1", "3:2", "2:3", "16:9", "9:16"]);
        let pick = |w, h| {
            nearest_aspect_ratio(
                Dimensions {
                    width: w,
                    height: h,
                },
                &list,
            )
        };
        assert_eq!(pick(1024, 1024), Some("1:1"));
        assert_eq!(pick(1536, 1024), Some("3:2"));
        assert_eq!(pick(1024, 1536), Some("2:3"));
        assert_eq!(pick(1792, 1024), Some("16:9"));
        assert_eq!(pick(1024, 1792), Some("9:16"));
    }

    #[test]
    fn picks_the_resolution_step() {
        let steps: Vec<ResolutionStep> = [(1024, "1k"), (1536, "1.5k"), (2048, "2k")]
            .iter()
            .map(|(m, v)| ResolutionStep {
                max_side: *m,
                value: v.to_string(),
            })
            .collect();
        let pick = |w, h| {
            resolution_for(
                Dimensions {
                    width: w,
                    height: h,
                },
                &steps,
            )
        };
        assert_eq!(pick(512, 512), Some("1k"));
        assert_eq!(pick(1024, 1024), Some("1k"));
        assert_eq!(pick(1792, 1024), Some("2k"));
        assert_eq!(pick(4096, 4096), Some("2k"));
    }
}
