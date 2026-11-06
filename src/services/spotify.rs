//! Spotify through MPRIS: amane's `Media` finds the player and its track; this adds
//! shuffle, loop, seeking and a local copy of the cover art (Spotify serves covers
//! over https, which amane can't draw directly).

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use amane::{Argument, Bus, Media, MediaPlayer, Service};


const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Spotify {
    pub running: bool,
    pub bus_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art: Option<PathBuf>,
    pub playing: bool,
    pub position: Duration,
    pub length: Duration,
    pub shuffle: bool,
    /// "None", "Track" or "Playlist".
    pub loop_status: String,
    track_id: String,
    art_url: String,
}

fn is_spotify(player: &MediaPlayer) -> bool {
    player.name().to_lowercase().contains("spotify") || player.identity().eq_ignore_ascii_case("spotify")
}

impl Spotify {
    fn poll(previous: &Spotify) -> Spotify {
        let found = {
            let media = Media::read();
            media.players().iter().find(|player| is_spotify(player)).cloned()
        };

        let Some(player) = found else {
            return Spotify::default();
        };

        let bus = Bus::session();
        let name = player.name().to_string();
        let metadata = bus.property(&name, PATH, PLAYER, "Metadata");

        let art_url = player.art_url().to_string();
        let art = if art_url == previous.art_url && previous.art.is_some() {
            previous.art.clone()
        } else {
            crate::services::media_art::fetch(&art_url)
        };

        Spotify {
            running: true,
            title: player.title().to_string(),
            artist: player.artist().to_string(),
            album: metadata.get("xesam:album").text().to_string(),
            art,
            playing: player.playing(),
            position: player.position(),
            length: player.length(),
            shuffle: bus.property(&name, PATH, PLAYER, "Shuffle").bool(),
            loop_status: bus.property(&name, PATH, PLAYER, "LoopStatus").text().to_string(),
            track_id: metadata.get("mpris:trackid").text().to_string(),
            art_url,
            bus_name: name,
        }
    }

    fn player() -> Option<(String, String)> {
        let spotify = Spotify::read();
        spotify.running.then(|| (spotify.bus_name.clone(), spotify.track_id.clone()))
    }

    pub fn play_pause() {
        Self::call("PlayPause");
    }

    pub fn next() {
        Self::call("Next");
    }

    pub fn previous() {
        Self::call("Previous");
    }

    fn call(method: &'static str) {
        let Some((name, _)) = Self::player() else {
            return;
        };
        thread::spawn(move || {
            Bus::session().call(&name, PATH, PLAYER, method, &[]);
        });
    }

    /// Seeks to a fraction of the track.
    pub fn seek(fraction: f32) {
        let (name, track, length) = {
            let spotify = Spotify::read();
            if !spotify.running || spotify.track_id.is_empty() {
                return;
            }
            (spotify.bus_name.clone(), spotify.track_id.clone(), spotify.length)
        };

        let target = length.mul_f32(fraction.clamp(0.0, 1.0));
        Spotify::write().position = target;

        thread::spawn(move || {
            let micros = target.as_micros() as i64;
            Bus::session().call(
                &name,
                PATH,
                PLAYER,
                "SetPosition",
                &[Argument::Path(track), Argument::Long(micros)],
            );
        });
    }

    pub fn toggle_shuffle() {
        let Some((name, _)) = Self::player() else {
            return;
        };
        let shuffle = !Spotify::read().shuffle;
        Spotify::write().shuffle = shuffle;
        thread::spawn(move || {
            Bus::session().set_property(&name, PATH, PLAYER, "Shuffle", Argument::Bool(shuffle));
        });
    }

    /// None → Playlist → Track → None, like Spotify's own button.
    pub fn cycle_loop() {
        let Some((name, _)) = Self::player() else {
            return;
        };
        let next = match Spotify::read().loop_status.as_str() {
            "Playlist" => "Track",
            "Track" => "None",
            _ => "Playlist",
        };
        Spotify::write().loop_status = next.to_string();
        thread::spawn(move || {
            Bus::session().set_property(&name, PATH, PLAYER, "LoopStatus", Argument::from(next));
        });
    }
}

impl Service for Spotify {
    fn new() -> Self {
        Self::default()
    }

    // polled outside the lock: a slow player or cover download never stalls a view
    fn listen() {
        loop {
            let previous = Spotify::read().clone();
            let next = Spotify::poll(&previous);
            if next != previous {
                *Spotify::write() = next;
            }
            thread::sleep(Duration::from_secs(1));
        }
    }
}
