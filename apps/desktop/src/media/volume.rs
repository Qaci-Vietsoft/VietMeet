//! Volume and mute of the operating system's speaker and microphone.
//!
//! WebRTC's device audio has no volume control, so the sliders of the device window move the
//! level of the sound card itself, like the Teams device settings. Linux talks to PulseAudio
//! (`pactl`, also served by PipeWire); other systems have no backend yet and the window then
//! points to the system sound settings.
use std::process::{Command, Stdio};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Speaker,
    Microphone,
}

/// What the sound card says about one device.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Level {
    /// 0.0..=1.0 (100 % of the device range).
    pub volume: f32,
    pub muted: bool,
}

/// Whether this system can change volumes from the app.
pub fn supported() -> bool {
    cfg!(target_os = "linux")
}

fn target(kind: Kind, name: Option<&str>) -> (&'static str, &'static str, String) {
    let default = match kind {
        Kind::Speaker => "@DEFAULT_SINK@",
        Kind::Microphone => "@DEFAULT_SOURCE@",
    };
    let name = name.filter(|n| !n.is_empty() && *n != "default");
    let (get, set) = match kind {
        Kind::Speaker => ("get-sink-volume", "set-sink-volume"),
        Kind::Microphone => ("get-source-volume", "set-source-volume"),
    };
    (get, set, name.unwrap_or(default).to_owned())
}

/// First percentage in `pactl get-*-volume` output: `Volume: front-left: 42000 /  64% / ...`.
pub fn parse_volume(output: &str) -> Option<f32> {
    let before = output.split('%').next()?;
    let digits: String = before
        .chars()
        .rev()
        .take_while(char::is_ascii_digit)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    digits
        .parse::<f32>()
        .ok()
        .map(|p| (p / 100.0).clamp(0.0, 1.0))
}

fn pactl(args: &[&str]) -> Option<String> {
    let out = Command::new("pactl")
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The PulseAudio device to control: `name` when the sound server knows it, else the default one
/// (WebRTC's device ids are not always PulseAudio names).
pub fn resolve(kind: Kind, name: Option<&str>) -> Option<String> {
    if !supported() {
        return None;
    }
    let (get, _, device) = target(kind, name);
    if pactl(&[get, &device]).is_some() {
        return Some(device);
    }
    let (_, _, default) = target(kind, None);
    pactl(&[get, &default]).map(|_| default)
}

/// Current level of the device (the default one when `name` is `None`).
pub fn read(kind: Kind, name: Option<&str>) -> Option<Level> {
    if !supported() {
        return None;
    }
    let (get, _, device) = target(kind, name);
    let volume = parse_volume(&pactl(&[get, &device])?)?;
    let mute = match kind {
        Kind::Speaker => "get-sink-mute",
        Kind::Microphone => "get-source-mute",
    };
    let muted = pactl(&[mute, &device]).is_some_and(|o| o.contains("yes"));
    Some(Level { volume, muted })
}

/// Set the volume, 0.0..=1.0. Runs in a short-lived thread: `pactl` takes a few milliseconds.
pub fn set_volume(kind: Kind, name: Option<String>, volume: f32) {
    if !supported() {
        return;
    }
    std::thread::spawn(move || {
        let (_, set, device) = target(kind, name.as_deref());
        let percent = format!("{}%", (volume.clamp(0.0, 1.0) * 100.0).round() as u32);
        pactl(&[set, &device, &percent]);
    });
}

pub fn set_muted(kind: Kind, name: Option<String>, muted: bool) {
    if !supported() {
        return;
    }
    std::thread::spawn(move || {
        let (_, _, device) = target(kind, name.as_deref());
        let command = match kind {
            Kind::Speaker => "set-sink-mute",
            Kind::Microphone => "set-source-mute",
        };
        pactl(&[command, &device, if muted { "1" } else { "0" }]);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_first_percentage() {
        let out = "Volume: front-left: 42000 /  64% / -11.00 dB,   front-right: 42000 /  64% / -11.00 dB\n";
        assert_eq!(parse_volume(out), Some(0.64));
        assert_eq!(
            parse_volume("Volume: mono: 65536 / 100% / 0.00 dB"),
            Some(1.0)
        );
        assert_eq!(parse_volume("Volume: mono: 0 / 0% / -inf dB"), Some(0.0));
        assert_eq!(parse_volume("Volume: mono: 90000 / 137% / 8 dB"), Some(1.0));
        assert_eq!(parse_volume("nothing"), None);
    }

    #[test]
    fn no_name_means_the_default_device() {
        assert_eq!(target(Kind::Speaker, None).2, "@DEFAULT_SINK@");
        assert_eq!(target(Kind::Microphone, Some("")).2, "@DEFAULT_SOURCE@");
        assert_eq!(
            target(Kind::Microphone, Some("alsa_input.usb")).2,
            "alsa_input.usb"
        );
    }
}
