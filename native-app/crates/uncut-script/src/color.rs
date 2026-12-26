use uncut_scene::Color;

const HELP: &str = "use \"#rgb\", \"#rrggbb\", \"#rrggbbaa\", \"rgb(0 0 0 / 40%)\", \
                    \"hsl(220 60% 14%)\", \"white\", \"black\" or \"transparent\"";

/// The colours a script can name.
pub fn parse_color(text: &str) -> Result<Color, String> {
    let known = match text {
        "white" => Some(Color([1.0; 4])),
        "black" => Some(Color([0.0, 0.0, 0.0, 1.0])),
        "transparent" => Some(Color::TRANSPARENT),
        _ => text
            .strip_prefix('#')
            .map_or_else(|| in_numbers(text), in_digits),
    };
    known.ok_or_else(|| format!("{text:?} isn't a colour: {HELP}"))
}

fn in_digits(hex: &str) -> Option<Color> {
    let digits: Vec<u32> = hex.chars().map(|c| c.to_digit(16)).collect::<Option<_>>()?;
    let channels: Vec<u32> = match digits.len() {
        3 | 4 => digits.iter().map(|digit| digit * 17).collect(),
        6 | 8 => digits
            .chunks(2)
            .map(|pair| pair[0] * 16 + pair[1])
            .collect(),
        _ => return None,
    };
    let mut color = [1.0; 4];
    for (own, channel) in color.iter_mut().zip(channels) {
        *own = channel as f32 / 255.0;
    }
    Some(Color(color))
}

fn in_numbers(text: &str) -> Option<Color> {
    let (name, inner) = text.strip_suffix(')')?.split_once('(')?;
    let parts: Vec<&str> = inner
        .split([',', ' ', '/'])
        .filter(|part| !part.is_empty())
        .collect();
    let (channels, alpha) = match parts[..] {
        [a, b, c] => ([a, b, c], 1.0),
        [a, b, c, alpha] => ([a, b, c], share(alpha)?),
        _ => return None,
    };
    let [r, g, b] = match name {
        "rgb" | "rgba" => {
            let [r, g, b] = channels.map(|part| part.parse::<f32>().ok());
            [r? / 255.0, g? / 255.0, b? / 255.0]
        }
        "hsl" | "hsla" => {
            let hue = channels[0].strip_suffix("deg").unwrap_or(channels[0]);
            from_hsl(hue.parse().ok()?, share(channels[1])?, share(channels[2])?)
        }
        _ => return None,
    };
    let color = [r, g, b, alpha];
    let is_finite = color.iter().all(|own| own.is_finite());
    is_finite.then(|| Color(color.map(|own| own.clamp(0.0, 1.0))))
}

/// A part of one, or percent.
fn share(text: &str) -> Option<f32> {
    match text.strip_suffix('%') {
        Some(percent) => Some(percent.parse::<f32>().ok()? / 100.0),
        None => text.parse().ok(),
    }
}

/// As CSS turns a hue in degrees, a saturation and a lightness into red, green and blue.
fn from_hsl(hue: f32, saturation: f32, lightness: f32) -> [f32; 3] {
    let lightness = lightness.clamp(0.0, 1.0);
    let reach = saturation.clamp(0.0, 1.0) * lightness.min(1.0 - lightness);
    [0.0, 8.0, 4.0].map(|start| {
        let place = (start + hue / 30.0).rem_euclid(12.0);
        lightness - reach * (place - 3.0).min(9.0 - place).clamp(-1.0, 1.0)
    })
}

/// Between two colours, as scripts write them.
pub(crate) fn mixed(from: &str, to: &str, share: f64) -> Result<String, String> {
    let (Color(from), Color(to)) = (parse_color(from)?, parse_color(to)?);
    let share = share.clamp(0.0, 1.0);
    let mut text = String::from("#");
    for (from, to) in from.into_iter().zip(to) {
        let value = uncut_maths::mix(from.into(), to.into(), share);
        text.push_str(&format!("{:02x}", (value * 255.0).round() as u8));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hues_are_those_of_css() {
        for (hsl, hex) in [
            ("hsl(220, 60%, 14%)", "#0e1d39"),
            ("hsl(-140 60% 14%)", "#0e1d39"),
            ("hsl(480deg 100% 50%)", "#00ff00"),
            ("hsla(0, 80%, 65%, 0.5)", "#ed5e5e80"),
        ] {
            assert_eq!(mixed(hsl, hsl, 0.0), mixed(hex, hex, 0.0), "{hsl}");
        }
        assert!(parse_color("hwb(1 2% 3%)").is_err() && parse_color("hsl(red 1% 2%)").is_err());
    }

    #[test]
    fn colours_are_read_in_every_form() {
        let grey = Color([0.0, 0.0, 0.0, 0.4]);
        for text in [
            "#00000066",
            "#0006",
            "rgb(0 0 0 / 40%)",
            "rgba(0, 0, 0, 0.4)",
        ] {
            assert_eq!(parse_color(text), Ok(grey), "{text}");
        }
        assert_eq!(parse_color("#fff"), parse_color("white"));
        for text in [
            "",
            "#",
            "#12345",
            "red",
            "rgb(1 2)",
            "rgb(a b c)",
            "rgb(0 0 0",
        ] {
            assert!(parse_color(text).is_err(), "{text}");
        }
    }

    #[test]
    fn colours_mix_channel_by_channel() {
        assert_eq!(mixed("#000000", "#ffffff", 0.5).as_deref(), Ok("#808080ff"));
        assert_eq!(
            mixed("#f00", "transparent", 2.0).as_deref(),
            Ok("#00000000")
        );
        assert!(mixed("Hello", "#fff", 0.5).is_err());
    }
}
