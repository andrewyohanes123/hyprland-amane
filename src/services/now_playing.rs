//! What's playing, through MPRIS: Spotify whenever it's open, otherwise the player
//! amane's `Media` considers active (the one playing, or the one shown last). This
//! adds shuffle, loop, seeking and a local copy of the cover art (players often serve
//! covers over https, which amane can't draw directly).

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use amane::{Argument, Bus, Media, MediaPlayer, Service, Value};

const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Debug, Default, Clone, PartialEq)]
pub struct NowPlaying {
    /// A player is open.
    pub active: bool,
    pub bus_name: String,
    /// The player's own name, like "Spotify" or "Mozilla Firefox".
    pub identity: String,
    pub is_spotify: bool,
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
    /// Not every player offers shuffle and loop.
    pub can_shuffle: bool,
    pub can_loop: bool,
    track_id: String,
    art_url: String,
}

fn is_spotify(player: &MediaPlayer) -> bool {
    player.name().to_lowercase().contains("spotify") || player.identity().eq_ignore_ascii_case("spotify")
}

/// Spotify first, then whichever player `Media` has active.
fn choose(players: &[MediaPlayer], active: Option<&MediaPlayer>) -> Option<MediaPlayer> {
    players.iter().find(|player| is_spotify(player)).or(active).cloned()
}

impl NowPlaying {
    fn poll(previous: &NowPlaying) -> NowPlaying {
        let found = {
            let media = Media::read();
            choose(media.players(), media.active())
        };

        let Some(player) = found else {
            return NowPlaying::default();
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

        let shuffle = bus.property(&name, PATH, PLAYER, "Shuffle");
        let loop_status = bus.property(&name, PATH, PLAYER, "LoopStatus");

        NowPlaying {
            active: true,
            identity: if player.identity().is_empty() { String::from("Media") } else { player.identity().to_string() },
            is_spotify: is_spotify(&player),
            title: player.title().to_string(),
            artist: player.artist().to_string(),
            album: metadata.get("xesam:album").text().to_string(),
            art,
            playing: player.playing(),
            position: player.position(),
            length: player.length(),
            can_shuffle: !matches!(shuffle, Value::Nothing),
            can_loop: !matches!(loop_status, Value::Nothing),
            shuffle: shuffle.bool(),
            loop_status: loop_status.text().to_string(),
            track_id: metadata.get("mpris:trackid").text().to_string(),
            art_url,
            bus_name: name,
        }
    }

    fn player() -> Option<(String, String)> {
        let playing = NowPlaying::read();
        playing.active.then(|| (playing.bus_name.clone(), playing.track_id.clone()))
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
            let playing = NowPlaying::read();
            if !playing.active || playing.track_id.is_empty() || playing.length.is_zero() {
                return;
            }
            (playing.bus_name.clone(), playing.track_id.clone(), playing.length)
        };

        let target = length.mul_f32(fraction.clamp(0.0, 1.0));
        NowPlaying::write().position = target;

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
        let shuffle = !NowPlaying::read().shuffle;
        NowPlaying::write().shuffle = shuffle;
        thread::spawn(move || {
            Bus::session().set_property(&name, PATH, PLAYER, "Shuffle", Argument::Bool(shuffle));
        });
    }

    /// None → Playlist → Track → None, like Spotify's own button.
    pub fn cycle_loop() {
        let Some((name, _)) = Self::player() else {
            return;
        };
        let next = match NowPlaying::read().loop_status.as_str() {
            "Playlist" => "Track",
            "Track" => "None",
            _ => "Playlist",
        };
        NowPlaying::write().loop_status = next.to_string();
        thread::spawn(move || {
            Bus::session().set_property(&name, PATH, PLAYER, "LoopStatus", Argument::from(next));
        });
    }
}

impl Service for NowPlaying {
    fn new() -> Self {
        Self::default()
    }

    // polled outside the lock: a slow player or cover download never stalls a view
    fn listen() {
        loop {
            let previous = NowPlaying::read().clone();
            let next = NowPlaying::poll(&previous);
            if next != previous {
                *NowPlaying::write() = next;
            }
            thread::sleep(Duration::from_secs(1));
        }
    }
}
