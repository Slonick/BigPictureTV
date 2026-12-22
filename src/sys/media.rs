use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use windows::core::Result;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Player, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

use crate::log;

/// A player that does not answer must not hold up game mode.
const TIMEOUT: Duration = Duration::from_secs(3);

/// Pauses every player that is playing. Players keep their position, which the
/// "stop" media key does not guarantee.
pub fn pause() {
    let (done, finished) = mpsc::channel();
    thread::spawn(move || {
        if let Err(error) = pause_all() {
            log::warn(&format!("Could not pause media: {error}"));
        }
        let _ = done.send(());
    });
    if finished.recv_timeout(TIMEOUT).is_err() {
        log::warn("Pausing media takes long, going on without waiting for it");
    }
}

fn pause_all() -> Result<()> {
    let players = Manager::RequestAsync()?.join()?.GetSessions()?;
    if players.Size()? == 0 {
        log::info("Media: Windows knows of no player");
    }
    for player in players {
        let name = player.SourceAppUserModelId().unwrap_or_default().to_string_lossy();
        match pause_player(&player) {
            Ok(outcome) => log::info(&format!("Media: {name} {outcome}")),
            Err(error) => log::warn(&format!("Media: {name} could not be paused: {error}")),
        }
    }
    Ok(())
}

fn status(player: &Player) -> Result<Status> {
    player.GetPlaybackInfo()?.PlaybackStatus()
}

fn pause_player(player: &Player) -> Result<&'static str> {
    match status(player)? {
        Status::Paused => return Ok("was paused already"),
        Status::Stopped | Status::Closed => return Ok("was not playing"),
        _ => {}
    }
    let accepted = player.TryPauseAsync()?.join()?
        // Some players only know the play/pause button, which must not start
        // one that is not playing.
        || (status(player)? == Status::Playing && player.TryTogglePlayPauseAsync()?.join()?);
    Ok(match (accepted, has_paused(player)?) {
        (_, true) => "was paused",
        (true, false) => "accepted the pause but still reports that it is playing",
        (false, false) => "refused to pause",
    })
}

/// Players report the change a moment after they accept the command.
fn has_paused(player: &Player) -> Result<bool> {
    for _ in 0..10 {
        if status(player)? != Status::Playing {
            return Ok(true);
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(false)
}
