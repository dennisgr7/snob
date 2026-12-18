//! A reel played by a real ffmpeg (`snob_engine::ffmpeg::play`): a clip
//! made at test time is decoded frame by frame with its sound, from any
//! frame, again and again as a loop restarts it; and nothing it started
//! outlives the app or the pipe it writes into.
//!
//! **Skips without ffmpeg, and fails under `SNOB_TEST_REQUIRE_FFMPEG=1`**, which
//! CI sets where it installs one.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use snob_engine::platform::ffmpeg::Ffmpeg;
use snob_engine::platform::ffmpeg::play::{
    Audio, CHANNELS, FrameRate, Layout, Source, Video, When,
};
use snob_engine::platform::system;

/// What the app's player is measured to need: every process gone within
/// 1.5 s of the app or its pipe (2026-11-22); more here for a loaded runner.
const GONE_WITHIN: Duration = Duration::from_secs(10);

/// The sample rate the clips are made and played at.
const RATE: u32 = 48_000;

/// The size of the clips, small so a test spends little on them.
const SIZE: (u32, u32) = (64, 96);

fn ffmpeg() -> Option<Ffmpeg> {
    let found = Ffmpeg::find(None);
    if found.is_none() {
        assert!(
            std::env::var_os("SNOB_TEST_REQUIRE_FFMPEG").is_none_or(|v| v != "1"),
            "SNOB_TEST_REQUIRE_FFMPEG=1 and no ffmpeg was found"
        );
        eprintln!("skipped: no ffmpeg on this machine");
    }
    found
}

/// A command that opens no console window on Windows.
fn quiet(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW.
        command.creation_flags(0x0800_0000);
    }
    command
}

fn make(ffmpeg: &Ffmpeg, args: &[String]) {
    let made = quiet(ffmpeg.path())
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
}

/// A gray video of `video_secs` at 30 fps and a tone of `audio_secs`, each in
/// a file of its own, as a reel's two tracks come.
fn clip(ffmpeg: &Ffmpeg, dir: &Path, video_secs: f64, audio_secs: f64) -> Source {
    let video = dir.join("video.mp4");
    let audio = dir.join("audio.m4a");
    let (w, h) = SIZE;
    make(
        ffmpeg,
        &[
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            format!("color=c=gray:s={w}x{h}:r=30:d={video_secs}"),
            "-c:v".into(),
            "mpeg4".into(),
            "-q:v".into(),
            "2".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-an".into(),
            video.display().to_string(),
        ],
    );
    make(
        ffmpeg,
        &[
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            format!("sine=frequency=440:sample_rate={RATE}:duration={audio_secs}"),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "128k".into(),
            "-vn".into(),
            audio.display().to_string(),
        ],
    );
    Source {
        video,
        audio,
        width: w,
        height: h,
        rate: FrameRate::new(30, 1).unwrap(),
    }
}

/// Every frame's index, and the first frame's bytes.
fn frames_of(video: &mut Video) -> (Vec<u64>, Vec<u8>) {
    let (mut indexes, mut first, mut frame) = (Vec::new(), Vec::new(), Vec::new());
    while let Some(index) = video.frames.read_into(&mut frame).unwrap() {
        assert_eq!(frame.len(), video.picture.frame_bytes());
        if first.is_empty() {
            first = frame.clone();
        }
        indexes.push(index);
    }
    (indexes, first)
}

/// How many samples, per channel, the sound holds to its end.
fn samples_of(audio: &mut Audio) -> usize {
    let mut bytes = Vec::new();
    audio.samples.read_to_end(&mut bytes).unwrap();
    let frame = 4 * usize::from(CHANNELS);
    assert_eq!(bytes.len() % frame, 0);
    bytes.len() / frame
}

/// A mid gray, as ffmpeg's `gray` (128) lands in limited range, within what
/// a lossy encode moves it.
fn gray(frame: &[u8], width: u32, height: u32) {
    let luma = (width * height) as usize;
    let mean = |bytes: &[u8]| bytes.iter().map(|b| f64::from(*b)).sum::<f64>() / bytes.len() as f64;
    let y = mean(&frame[..luma]);
    let c = mean(&frame[luma..]);
    assert!((y - 126.0).abs() < 8.0, "Y {y}");
    assert!((c - 128.0).abs() < 8.0, "chroma {c}");
}

#[test]
fn a_clip_made_now_is_decoded_frame_by_frame_with_its_sound() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = clip(&ffmpeg, dir.path(), 2.0, 2.0);
    let mut playing = ffmpeg
        .play(&source, 0, SIZE, When::Now, Some(RATE))
        .unwrap();
    let picture = playing.video.picture;
    assert_eq!((picture.width, picture.height), SIZE);
    assert_eq!(picture.layout, Layout::I420);
    let (indexes, first) = frames_of(&mut playing.video);
    assert_eq!(indexes, (0..60).collect::<Vec<_>>());
    gray(&first, picture.width, picture.height);
    let audio = playing.audio.as_mut().unwrap();
    assert_eq!(audio.rate, RATE);
    let samples = samples_of(audio);
    assert!(samples.abs_diff(2 * RATE as usize) <= 1024, "{samples}");
}

#[test]
fn a_smaller_column_gets_frames_of_its_own_size() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = clip(&ffmpeg, dir.path(), 1.0, 1.0);
    let mut video = ffmpeg.video(&source, 0, (33, 49), When::Now).unwrap();
    assert_eq!((video.picture.width, video.picture.height), (32, 48));
    assert_eq!(video.picture.frame_bytes(), 32 * 48 * 3 / 2);
    let (indexes, first) = frames_of(&mut video);
    assert_eq!(indexes.len(), 30);
    gray(&first, 32, 48);
}

/// Through the hardware decoder where one is chosen, or software where it
/// cannot take the clip: the frames come in the layout the reader is told.
#[test]
fn a_pair_started_ahead_decodes_in_the_layout_it_names() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = clip(&ffmpeg, dir.path(), 1.0, 1.0);
    let mut video = ffmpeg.video(&source, 0, SIZE, When::Ahead).unwrap();
    let expected = if cfg!(windows) {
        Layout::Nv12
    } else {
        Layout::I420
    };
    assert_eq!(video.picture.layout, expected);
    let (indexes, first) = frames_of(&mut video);
    assert_eq!(indexes.len(), 30);
    gray(&first, SIZE.0, SIZE.1);
}

#[test]
fn a_pair_started_at_a_frame_starts_both_at_its_time() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = clip(&ffmpeg, dir.path(), 2.0, 2.0);
    let mut whole = ffmpeg.audio(&source, 0, RATE).unwrap();
    let all = samples_of(&mut whole);
    let mut playing = ffmpeg
        .play(&source, 30, SIZE, When::Now, Some(RATE))
        .unwrap();
    let (indexes, _) = frames_of(&mut playing.video);
    assert_eq!(indexes, (30..60).collect::<Vec<_>>());
    let rest = samples_of(playing.audio.as_mut().unwrap());
    // Cut after decoding, so exact to the sample but for the resampler's
    // rounding at the cut.
    assert!(rest.abs_diff(all - RATE as usize) <= 2, "{all} then {rest}");
}

/// A loop is both processes started again at frame 0: every loop of an
/// unequal pair (2.0 s of video, 2.04 s of sound) is the same as the first.
#[test]
fn a_pair_of_unequal_lengths_restarts_alike_over_ten_loops() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = clip(&ffmpeg, dir.path(), 2.0, 2.04);
    let mut first = None;
    for round in 0..10 {
        let mut playing = ffmpeg
            .play(&source, 0, SIZE, When::Now, Some(RATE))
            .unwrap();
        let (indexes, _) = frames_of(&mut playing.video);
        let samples = samples_of(playing.audio.as_mut().unwrap());
        assert_eq!(indexes.first(), Some(&0), "loop {round}");
        let this = (indexes.len(), samples);
        match first {
            None => first = Some(this),
            Some(first) => assert_eq!(this, first, "loop {round}"),
        }
    }
    let (frames, samples) = first.unwrap();
    assert_eq!(frames, 60);
    assert!(samples > frames * RATE as usize / 30, "{samples}");
}

/// Dropping what reads them, as the player does when it lets a pair go,
/// ends both ffmpeg though nothing kills them.
#[test]
fn a_closed_pipe_ends_its_ffmpeg() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = clip(&ffmpeg, dir.path(), 20.0, 20.0);
    let playing = ffmpeg
        .play(&source, 0, SIZE, When::Now, Some(RATE))
        .unwrap();
    let mut video = playing.video.process;
    let mut audio = playing.audio.unwrap().process;
    drop(playing.video.frames);
    let started = Instant::now();
    while !(video.nothing_left() && audio.nothing_left()) {
        assert!(
            started.elapsed() < GONE_WITHIN,
            "an ffmpeg outlived its pipe"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether the process `pid` still runs.
#[cfg(windows)]
fn alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: opens a handle that is closed below.
    let handle = unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            pid,
        )
    };
    if handle.is_null() {
        return false;
    }
    // SAFETY: a process handle opened above, asked without waiting, closed once.
    unsafe {
        let ended = WaitForSingleObject(handle, 0) == WAIT_OBJECT_0;
        CloseHandle(handle);
        !ended
    }
}

/// Whether the process `pid` still runs; a zombie waiting for a parent that
/// is gone does not.
#[cfg(target_os = "linux")]
fn alive(pid: u32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let state = stat
        .rsplit_once(')')
        .and_then(|(_, rest)| rest.trim_start().chars().next());
    !matches!(state, Some('Z' | 'X') | None)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 sends nothing; it asks whether the process exists.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

/// Set for the process [`plays_until_it_is_killed`] runs in: the directory
/// its clip is in and its ids go to.
const PLAYER: &str = "SNOB_TEST_PLAYER_DIR";

/// Not a test of its own: the app that [`a_player_killed_leaves_no_ffmpeg`]
/// starts and kills.
#[test]
#[ignore = "started by a_player_killed_leaves_no_ffmpeg"]
fn plays_until_it_is_killed() {
    let Some(dir) = std::env::var_os(PLAYER).map(PathBuf::from) else {
        return;
    };
    let ffmpeg = Ffmpeg::find(None).unwrap();
    let source = Source {
        video: dir.join("video.mp4"),
        audio: dir.join("audio.m4a"),
        width: SIZE.0,
        height: SIZE.1,
        rate: FrameRate::new(30, 1).unwrap(),
    };
    let playing = ffmpeg
        .play(&source, 0, SIZE, When::Now, Some(RATE))
        .unwrap();
    // A launcher in front of ffmpeg (a package manager's shim) starts it a
    // moment after it runs itself.
    std::thread::sleep(Duration::from_millis(500));
    let mut ids = playing.video.process.ids();
    ids.extend(playing.audio.as_ref().unwrap().process.ids());
    let ids: Vec<String> = ids.iter().map(u32::to_string).collect();
    std::fs::write(dir.join("ids.part"), ids.join("\n")).unwrap();
    std::fs::rename(dir.join("ids.part"), dir.join("ids")).unwrap();
    std::thread::sleep(Duration::from_secs(120));
    drop(playing);
}

/// The app killed outright, as Task Manager or `kill -9` does, while both
/// ffmpeg wait on their pipes: none of them is left.
#[test]
fn a_player_killed_leaves_no_ffmpeg() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    clip(&ffmpeg, dir.path(), 20.0, 20.0);
    let mut player = quiet(&std::env::current_exe().unwrap())
        .args([
            "plays_until_it_is_killed",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env(PLAYER, dir.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let said = dir.path().join("ids");
    let started = Instant::now();
    while !said.is_file() {
        if let Some(status) = player.try_wait().unwrap() {
            panic!("the player ended first: {status}");
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "the player never played"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let ids: Vec<u32> = std::fs::read_to_string(&said)
        .unwrap()
        .lines()
        .map(|id| id.parse().unwrap())
        .collect();
    assert!(ids.len() >= 2, "{ids:?}");
    assert!(ids.iter().all(|id| alive(*id)), "{ids:?}");
    player.kill().unwrap();
    player.wait().unwrap();
    let killed = Instant::now();
    while ids.iter().any(|id| alive(*id)) {
        assert!(
            killed.elapsed() < GONE_WITHIN,
            "left running: {:?}",
            ids.iter().filter(|id| alive(**id)).collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A long-lived program started as a browser is, through the protocol's pipe.
fn a_browser() -> system::pipe::BrowserProcess {
    let (program, args): (PathBuf, Vec<String>) = if cfg!(windows) {
        let shell = std::env::var_os("ComSpec")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32\cmd.exe"));
        (shell, vec!["/C".into(), "ping -n 60 127.0.0.1 >NUL".into()])
    } else {
        (
            PathBuf::from("/bin/sh"),
            vec!["-c".into(), "sleep 60".into()],
        )
    };
    system::pipe::spawn(&program, &args).unwrap().0
}

/// Browsers started on another thread while pairs start: every frame pipe
/// still ends when its ffmpeg does, so no browser holds an end of one.
#[test]
fn a_browser_started_during_a_play_start_holds_no_frame_pipe() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = clip(&ffmpeg, dir.path(), 0.5, 0.5);
    let (go, starts) = mpsc::channel::<()>();
    let (made, browsers) = mpsc::channel();
    let starter = std::thread::spawn(move || {
        while starts.recv().is_ok() {
            made.send(a_browser()).unwrap();
        }
    });
    let mut kept = Vec::new();
    for round in 0..12 {
        go.send(()).unwrap();
        let playing = ffmpeg
            .play(&source, 0, SIZE, When::Now, Some(RATE))
            .unwrap();
        let (done, ended) = mpsc::channel();
        std::thread::spawn(move || {
            let mut playing = playing;
            let (indexes, _) = frames_of(&mut playing.video);
            let samples = samples_of(playing.audio.as_mut().unwrap());
            let _ = done.send((indexes.len(), samples));
        });
        let (frames, samples) = ended
            .recv_timeout(Duration::from_secs(30))
            .unwrap_or_else(|_| panic!("round {round}: a pipe never ended"));
        assert_eq!(frames, 15, "round {round}");
        assert!(samples > 0, "round {round}");
        kept.push(browsers.recv().unwrap());
    }
    drop(go);
    starter.join().unwrap();
    for mut browser in kept {
        browser.kill();
    }
}
