use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::how::Step;

pub(crate) const EXE: &str = if cfg!(windows) { "snob.exe" } else { "snob" };

fn tar() -> PathBuf {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| OsString::from(r"C:\Windows"));
        PathBuf::from(root).join("System32").join("tar.exe")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("tar")
    }
}

pub(crate) fn unpack(archive: &Path, into: &Path, top: &str) -> anyhow::Result<PathBuf> {
    if into.exists() {
        std::fs::remove_dir_all(into)?;
    }
    std::fs::create_dir_all(into)?;
    let mut command = Command::new(tar());
    command
        .arg(if cfg!(windows) { "-xf" } else { "-xzf" })
        .arg(archive)
        .arg("-C")
        .arg(into)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let out = command.output()?;
    anyhow::ensure!(
        out.status.success(),
        "tar could not unpack {}: {}",
        archive.display(),
        String::from_utf8_lossy(&out.stderr).trim()
    );
    let held = into.join(top);
    file_in(&held, EXE)?;
    Ok(held)
}

pub(crate) fn file_in(held: &Path, name: &str) -> anyhow::Result<PathBuf> {
    let file = held.join(name);
    let regular = std::fs::symlink_metadata(&file).is_ok_and(|meta| meta.file_type().is_file());
    anyhow::ensure!(
        regular,
        "the archive holds no {name} under {}",
        held.file_name().unwrap_or_default().to_string_lossy()
    );
    Ok(file)
}

pub(crate) struct Swap {
    pub exe: PathBuf,
    pub new: PathBuf,
}

fn written_beside(exe: &Path) -> PathBuf {
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    if cfg!(windows) {
        exe.with_file_name(format!("{name}.new"))
    } else {
        exe.with_file_name(format!(".{name}.update-{}", std::process::id()))
    }
}

fn write_beside(swap: &Swap) -> std::io::Result<()> {
    let beside = written_beside(&swap.exe);
    #[cfg(windows)]
    {
        let old = old_of(&swap.exe);
        if old.exists() {
            std::fs::remove_file(&old)?;
        }
    }
    std::fs::copy(&swap.new, &beside)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&beside, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open(&beside)?
        .sync_all()
}

#[cfg(unix)]
fn swap_in(exe: &Path) -> std::io::Result<()> {
    std::fs::rename(written_beside(exe), exe)
}

#[cfg(windows)]
fn swap_in(exe: &Path) -> std::io::Result<()> {
    let old = old_of(exe);
    let moved = match std::fs::rename(exe, &old) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    std::fs::rename(written_beside(exe), exe).inspect_err(|_| {
        if moved {
            let _ = std::fs::rename(&old, exe);
        }
    })
}

pub(crate) fn replace_all(swaps: &[Swap]) -> std::io::Result<()> {
    replace_all_with(swaps, swap_in)
}

fn replace_all_with(
    swaps: &[Swap],
    mut swap: impl FnMut(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let forget = || {
        for swap in swaps {
            let _ = std::fs::remove_file(written_beside(&swap.exe));
        }
    };
    if let Err(e) = swaps.iter().try_for_each(write_beside) {
        forget();
        return Err(e);
    }
    let swapped = swaps.iter().try_for_each(|entry| swap(&entry.exe));
    if swapped.is_err() {
        forget();
    }
    swapped
}

fn old_of(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    exe.with_file_name(name)
}

pub(crate) trait Setup {
    fn run(&self, setup: &Path, into: &Path, log: &Path) -> anyhow::Result<()>;
}

pub(crate) struct Inno;

impl Setup for Inno {
    #[cfg(windows)]
    fn run(&self, setup: &Path, into: &Path, log: &Path) -> anyhow::Result<()> {
        use std::os::windows::process::CommandExt;
        let into = crate::platform::system::exe::without_verbatim(into.to_path_buf());
        let status = Command::new(setup)
            .args([
                "/VERYSILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/SP-",
                "/NOCLOSEAPPLICATIONS",
            ])
            .raw_arg(format!("/DIR=\"{}\"", into.display()))
            .raw_arg(format!("/LOG=\"{}\"", log.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| anyhow::anyhow!("the installer could not run: {e}"))?;
        anyhow::ensure!(
            status.success(),
            "the installer failed ({status}); see {}",
            log.display()
        );
        Ok(())
    }

    #[cfg(not(windows))]
    fn run(&self, _: &Path, _: &Path, _: &Path) -> anyhow::Result<()> {
        anyhow::bail!("the installer runs on Windows alone")
    }
}

pub(crate) fn install(
    binaries: &[PathBuf],
    setup: &Path,
    into: &Path,
    runner: &dyn Setup,
) -> anyhow::Result<()> {
    let mut aside = Vec::new();
    let mut set_aside = || -> std::io::Result<()> {
        for binary in binaries.iter().filter(|binary| binary.exists()) {
            let old = old_of(binary);
            if old.exists() {
                std::fs::remove_file(&old)?;
            }
            std::fs::rename(binary, &old)?;
            aside.push((binary.clone(), old.clone()));
            std::fs::copy(&old, binary)?;
        }
        Ok(())
    };
    let installed = set_aside()
        .map_err(anyhow::Error::from)
        .and_then(|()| runner.run(setup, into, &setup.with_extension("log")))
        .and_then(|()| {
            anyhow::ensure!(
                into.join(EXE).is_file(),
                "the installer left no {EXE} in {}",
                into.display()
            );
            Ok(())
        });
    for (binary, old) in &aside {
        if installed.is_ok() {
            let _ = std::fs::remove_file(old);
        } else if !binary.exists() {
            let _ = std::fs::rename(old, binary);
        }
    }
    installed
}

pub(crate) fn sweep_old(exe: &Path) {
    #[cfg(windows)]
    {
        let old = old_of(exe);
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
    }
    #[cfg(not(windows))]
    let _ = exe;
}

#[cfg(unix)]
pub(crate) fn run_again(exe: &Path) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    Command::new(exe).args(std::env::args_os().skip(1)).exec()
}

pub enum Output<'a> {
    Log(&'a Path),
    Shown,
}

pub fn run_steps(steps: &[Step], output: &Output<'_>) -> anyhow::Result<()> {
    for step in steps {
        let mut command = Command::new(&step.program);
        command.args(&step.args).stdin(Stdio::null());
        for (name, value) in &step.env {
            command.env(name, value);
        }
        match output {
            Output::Log(log) => {
                let file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(log)?;
                use std::io::Write;
                writeln!(&file, "$ {}", shown(step))?;
                command.stdout(file.try_clone()?).stderr(file);
            }
            Output::Shown => {
                command.stdout(std::io::stderr()).stderr(std::io::stderr());
            }
        }
        let status = command
            .status()
            .map_err(|e| anyhow::anyhow!("{} could not run: {e}", step.program.display()))?;
        anyhow::ensure!(status.success(), "\"{}\" failed ({status})", shown(step));
    }
    Ok(())
}

pub(crate) fn shown(step: &Step) -> String {
    std::iter::once(step.program.as_os_str())
        .chain(step.args.iter().map(OsString::as_os_str))
        .map(|part| part.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swap(exe: &Path, new: &Path) -> Swap {
        Swap {
            exe: exe.to_path_buf(),
            new: new.to_path_buf(),
        }
    }

    fn left_in(dir: &Path) -> Vec<String> {
        let mut left: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        left
    }

    #[test]
    fn a_replacement_that_cannot_be_made_leaves_the_old_binary() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join(EXE);
        std::fs::write(&exe, "old").unwrap();

        assert!(replace_all(&[swap(&exe, &tmp.path().join("missing"))]).is_err());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "old");
        assert_eq!(left_in(tmp.path()), [EXE.to_string()]);
    }

    #[test]
    fn two_binaries_are_replaced_together_or_neither_is() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let (app, exe) = (bin.join("app"), bin.join(EXE));
        let new = tmp.path().join("new");
        std::fs::write(&app, "old app").unwrap();
        std::fs::write(&exe, "old").unwrap();
        std::fs::write(&new, "new").unwrap();

        let missing = tmp.path().join("missing");
        assert!(replace_all(&[swap(&app, &new), swap(&exe, &missing)]).is_err());
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "old app");
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "old");
        let mut both = ["app".to_string(), EXE.to_string()];
        both.sort();
        assert_eq!(left_in(&bin), both);

        replace_all(&[swap(&app, &new), swap(&exe, &new)]).unwrap();
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
        sweep_old(&app);
        sweep_old(&exe);
        assert_eq!(left_in(&bin), both);
    }

    #[test]
    fn three_binaries_are_written_whole_and_swapped_in_order_or_none_is() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let ffmpeg = bin.join(super::super::edition::FFMPEG);
        let app = bin.join(super::super::edition::APP);
        let exe = bin.join(EXE);
        std::fs::write(&ffmpeg, "old ffmpeg").unwrap();
        std::fs::write(&app, "old app").unwrap();
        std::fs::write(&exe, "old snob").unwrap();

        let new_ffmpeg = tmp.path().join("new-ffmpeg");
        let new_app = tmp.path().join("new-app");
        let new_exe = tmp.path().join("new-snob");
        std::fs::write(&new_ffmpeg, "new ffmpeg").unwrap();
        std::fs::write(&new_app, "new app").unwrap();
        std::fs::write(&new_exe, "new snob").unwrap();

        let missing = tmp.path().join("missing");
        assert!(
            replace_all(&[
                swap(&ffmpeg, &new_ffmpeg),
                swap(&app, &new_app),
                swap(&exe, &missing),
            ])
            .is_err()
        );
        assert_eq!(std::fs::read_to_string(&ffmpeg).unwrap(), "old ffmpeg");
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "old app");
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "old snob");
        let mut all = [
            super::super::edition::FFMPEG.to_string(),
            super::super::edition::APP.to_string(),
            EXE.to_string(),
        ];
        all.sort();
        assert_eq!(left_in(&bin), all);

        let mut order = Vec::new();
        let swaps = [
            swap(&ffmpeg, &new_ffmpeg),
            swap(&app, &new_app),
            swap(&exe, &new_exe),
        ];
        replace_all_with(&swaps, |target| {
            if order.is_empty() {
                assert_eq!(
                    std::fs::read_to_string(written_beside(&ffmpeg)).unwrap(),
                    "new ffmpeg"
                );
                assert_eq!(
                    std::fs::read_to_string(written_beside(&app)).unwrap(),
                    "new app"
                );
                assert_eq!(
                    std::fs::read_to_string(written_beside(&exe)).unwrap(),
                    "new snob"
                );
            }
            order.push(target.to_path_buf());
            swap_in(target)
        })
        .unwrap();
        assert_eq!(order, [ffmpeg.clone(), app.clone(), exe.clone()]);
        assert_eq!(std::fs::read_to_string(&ffmpeg).unwrap(), "new ffmpeg");
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "new app");
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new snob");
        sweep_old(&ffmpeg);
        sweep_old(&app);
        sweep_old(&exe);
        assert_eq!(left_in(&bin), all);
    }

    #[test]
    fn a_missing_first_binary_is_placed_before_the_others_are_swapped() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let ffmpeg = bin.join(super::super::edition::FFMPEG);
        let app = bin.join(super::super::edition::APP);
        let exe = bin.join(EXE);
        std::fs::write(&app, "old app").unwrap();
        std::fs::write(&exe, "old snob").unwrap();

        let new_ffmpeg = tmp.path().join("new-ffmpeg");
        let new_app = tmp.path().join("new-app");
        let new_exe = tmp.path().join("new-snob");
        std::fs::write(&new_ffmpeg, "new ffmpeg").unwrap();
        std::fs::write(&new_app, "new app").unwrap();
        std::fs::write(&new_exe, "new snob").unwrap();

        let missing = tmp.path().join("missing");
        assert!(
            replace_all(&[
                swap(&ffmpeg, &new_ffmpeg),
                swap(&app, &new_app),
                swap(&exe, &missing),
            ])
            .is_err()
        );
        assert!(!ffmpeg.exists());
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "old app");
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "old snob");
        let mut two = [super::super::edition::APP.to_string(), EXE.to_string()];
        two.sort();
        assert_eq!(left_in(&bin), two);

        let mut order = Vec::new();
        let swaps = [
            swap(&ffmpeg, &new_ffmpeg),
            swap(&app, &new_app),
            swap(&exe, &new_exe),
        ];
        replace_all_with(&swaps, |target| {
            order.push(target.to_path_buf());
            swap_in(target)
        })
        .unwrap();
        assert_eq!(order, [ffmpeg.clone(), app.clone(), exe.clone()]);
        assert_eq!(std::fs::read_to_string(&ffmpeg).unwrap(), "new ffmpeg");
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "new app");
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new snob");
        sweep_old(&ffmpeg);
        sweep_old(&app);
        sweep_old(&exe);
        let mut all = [
            super::super::edition::FFMPEG.to_string(),
            super::super::edition::APP.to_string(),
            EXE.to_string(),
        ];
        all.sort();
        assert_eq!(left_in(&bin), all);
    }

    #[test]
    fn a_replacement_leaves_the_new_binary_and_nothing_half_written() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join(EXE);
        let new = tmp.path().join("new");
        std::fs::write(&exe, "old").unwrap();
        std::fs::write(&new, "new").unwrap();

        replace_all(&[swap(&exe, &new)]).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
        sweep_old(&exe);
        let mut expected = [EXE.to_string(), "new".to_string()];
        expected.sort();
        assert_eq!(left_in(tmp.path()), expected);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&exe).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_release_archive_is_unpacked_and_its_binary_found() {
        let tmp = tempfile::tempdir().unwrap();
        let top = "snob-v9.9.9-test";
        std::fs::create_dir(tmp.path().join(top)).unwrap();
        std::fs::write(tmp.path().join(top).join(EXE), "binary").unwrap();
        let archive = tmp.path().join("a.tar.gz");
        let made = Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(tmp.path())
            .arg(top)
            .status()
            .unwrap();
        assert!(made.success());

        let into = tmp.path().join("x");
        let held = unpack(&archive, &into, top).unwrap();
        let binary = file_in(&held, EXE).unwrap();
        assert_eq!(std::fs::read_to_string(binary).unwrap(), "binary");
        assert!(file_in(&held, "snob-desktop").is_err());
        assert!(unpack(&archive, &into, "snob-v1.0.0-other").is_err());
    }

    #[test]
    fn a_failed_step_stops_the_rest_and_says_which() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("update.log");
        let step = |ok: bool| Step {
            program: if cfg!(windows) {
                "cmd".into()
            } else {
                "sh".into()
            },
            args: if cfg!(windows) {
                vec!["/c".into(), format!("exit {}", u8::from(!ok)).into()]
            } else {
                vec!["-c".into(), format!("exit {}", u8::from(!ok)).into()]
            },
            env: Vec::new(),
        };
        assert!(run_steps(&[step(true)], &Output::Log(&log)).is_ok());
        let failed = run_steps(&[step(false), step(true)], &Output::Log(&log)).unwrap_err();
        assert!(failed.to_string().contains("exit 1"), "{failed}");
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 2);
    }
}
