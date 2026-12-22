use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use snob_core::model::printable;

pub const ABANDONED_AFTER: std::time::Duration = std::time::Duration::from_secs(6 * 3600);

pub fn default_path(in_dir: &Path, stem: &str, extension: &str) -> Result<PathBuf> {
    usable_stem(stem)?;
    let name = format!("{stem}.{extension}");
    if in_dir.join(&name).exists() {
        return Err(already_there(&name));
    }
    Ok(name.into())
}

pub(crate) struct Part(pub(crate) PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn already_there(name: &str) -> anyhow::Error {
    anyhow!("{name} already exists here. Use -o to say where the result should go")
}

pub(crate) fn place_new(part: &Path, dir: &Path, stem: &str, extension: &str) -> Result<PathBuf> {
    let placed = default_path(dir, stem, extension).and_then(|name| {
        let path = dir.join(&name);
        match link_new(part, &path).or_else(|_| claim_and_rename(part, &path)) {
            Ok(true) => Ok(path),
            Ok(false) => Err(already_there(&name.to_string_lossy())),
            Err(e) => Err(anyhow::Error::new(e)
                .context(format!("could not move into place {}", path.display()))),
        }
    });
    let _ = std::fs::remove_file(part);
    placed
}

fn link_new(part: &Path, path: &Path) -> std::io::Result<bool> {
    match std::fs::hard_link(part, path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

fn claim_and_rename(part: &Path, path: &Path) -> std::io::Result<bool> {
    match create_new_private(path) {
        Ok(claim) => drop(claim),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        Err(e) => return Err(e),
    }
    std::fs::rename(part, path)
        .map(|()| true)
        .inspect_err(|_| drop(std::fs::remove_file(path)))
}

pub fn usable_stem(stem: &str) -> Result<()> {
    #[rustfmt::skip]
    const RESERVED: [&str; 24] = [
        "con", "prn", "aux", "nul", "conin$", "conout$",
        "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9",
        "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];

    let device = stem.split('.').next().unwrap_or(stem).to_ascii_lowercase();

    let usable = !stem.is_empty()
        && stem.len() <= 64
        && !stem.starts_with('.')
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
        && !RESERVED.contains(&device.as_str());

    if !usable {
        return Err(anyhow!(
            "\"{}\" cannot be used as a file name here. \
             Use -o to say where the result should go",
            printable(stem)
        ));
    }
    Ok(())
}

pub fn write_bytes(bytes: &[u8], destination: Option<&Path>) -> Result<()> {
    match file_named(destination) {
        Some(path) => {
            write_whole(path, bytes)
                .with_context(|| format!("could not write {}", path.display()))?;
            crate::foundations::host::info(&format!("Written to {}", path.display()));
            Ok(())
        }
        None => write_stdout(bytes),
    }
}

fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let part = Part(dir.join(format!(".{name}.{}.part", std::process::id())));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part.0)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&part.0, path)
}

pub fn create_new(path: &Path) -> Result<std::fs::File> {
    create_new_private(path).with_context(|| format!("could not create {}", path.display()))
}

pub fn create_numbered(
    dir: &Path,
    stem: &str,
    extension: &str,
) -> Result<(PathBuf, std::fs::File)> {
    usable_stem(stem)?;
    for n in 1..1000 {
        let name = match n {
            1 => format!("{stem}.{extension}"),
            n => format!("{stem} ({n}).{extension}"),
        };
        let path = dir.join(name);
        match create_new_private(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                return Err(
                    anyhow::Error::new(e).context(format!("could not create {}", path.display()))
                );
            }
        }
    }
    Err(already_there(&format!("{stem}.{extension}")))
}

fn create_new_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

pub struct Replacing {
    file: Option<std::fs::File>,
    part: Option<PathBuf>,
    path: PathBuf,
}

impl Replacing {
    pub fn open(path: &Path) -> Result<Self> {
        let not_written = |e: std::io::Error| anyhow!("could not write {}: {e}", path.display());
        let existing = std::fs::metadata(path).ok();
        if existing.as_ref().is_some_and(std::fs::Metadata::is_dir) {
            return Err(anyhow!(
                "{} is a directory; -o names the file this one download goes to",
                path.display()
            ));
        }
        if existing.as_ref().is_some_and(|meta| !meta.is_file()) {
            let file = std::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .map_err(not_written)?;
            return Ok(Self {
                file: Some(file),
                part: None,
                path: path.to_path_buf(),
            });
        }
        let target = match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                std::fs::canonicalize(path).map_err(not_written)?
            }
            _ => path.to_path_buf(),
        };
        let name = target
            .file_name()
            .ok_or_else(|| anyhow!("{} names no file", path.display()))?
            .to_string_lossy()
            .into_owned();
        let dir = match target.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let part = dir.join(format!(".{name}.{}.part", std::process::id()));
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)
            .map_err(not_written)?;
        if let Some(meta) = existing {
            let _ = std::fs::set_permissions(&part, meta.permissions());
        }
        Ok(Self {
            file: Some(file),
            part: Some(part),
            path: target,
        })
    }

    pub fn file(&mut self) -> &mut std::fs::File {
        self.file.as_mut().expect("open until committed or dropped")
    }

    pub fn commit(mut self) -> Result<()> {
        let mut file = self.file.take().expect("open until committed or dropped");
        let Some(part) = self.part.take() else {
            return file
                .flush()
                .with_context(|| format!("could not finish writing {}", self.path.display()));
        };
        let synced = file.sync_all();
        drop(file);
        let finished = synced
            .with_context(|| format!("could not finish writing {}", self.path.display()))
            .and_then(|()| {
                std::fs::rename(&part, &self.path)
                    .with_context(|| format!("could not move into place {}", self.path.display()))
            });
        if finished.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        finished
    }
}

impl Drop for Replacing {
    fn drop(&mut self) {
        drop(self.file.take());
        if let Some(part) = self.part.take() {
            let _ = std::fs::remove_file(part);
        }
    }
}

pub fn is_stdout(path: &Path) -> bool {
    path.as_os_str() == "-"
}

pub fn file_named(destination: Option<&Path>) -> Option<&Path> {
    destination.filter(|path| !is_stdout(path))
}

pub fn one_file_to_stdout(files: usize) -> Result<()> {
    if files != 1 {
        return Err(several_to_stdout(files));
    }
    no_terminal_for_a_file()
}

pub fn stdout_download_ahead(destination: Option<&Path>, at_least: Option<usize>) -> Result<()> {
    if !destination.is_some_and(is_stdout) {
        return Ok(());
    }
    if let Some(files) = at_least
        && files > 1
    {
        return Err(several_to_stdout(files));
    }
    no_terminal_for_a_file()
}

fn several_to_stdout(files: usize) -> anyhow::Error {
    anyhow!(
        "-o - writes one file to standard output, and this is {files}; name a \
         directory with -o for several"
    )
}

fn no_terminal_for_a_file() -> Result<()> {
    use std::io::IsTerminal;
    if std::io::stdout().is_terminal() {
        return Err(anyhow!(
            "-o - writes the file itself to standard output, which is a terminal here; \
             redirect it to a file or pipe it into another program"
        ));
    }
    Ok(())
}

#[derive(Default)]
pub struct StdoutSink {
    closed: bool,
}

impl StdoutSink {
    pub fn finish<T, E: Into<anyhow::Error>>(mut self, result: Result<T, E>) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        result.map_err(Into::into)?;
        match std::io::Write::flush(&mut self) {
            Ok(()) => Ok(()),
            Err(_) if self.closed => Ok(()),
            Err(e) => Err(anyhow::Error::new(e).context("could not write the file")),
        }
    }
}

impl std::io::Write for StdoutSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = std::io::stdout().write(buf);
        self.note(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let flushed = std::io::stdout().flush();
        self.note(flushed)
    }
}

impl StdoutSink {
    fn note<T>(&mut self, result: std::io::Result<T>) -> std::io::Result<T> {
        if let Err(e) = &result
            && e.kind() == std::io::ErrorKind::BrokenPipe
        {
            self.closed = true;
        }
        result
    }
}

fn write_stdout(bytes: &[u8]) -> Result<()> {
    let stdout = std::io::stdout();
    let mut locked = stdout.lock();
    for step in [locked.write_all(bytes), locked.flush()] {
        match step {
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
            other => other.context("could not write the result")?,
        }
    }
    Ok(())
}

pub fn say_line(line: std::fmt::Arguments<'_>) {
    let stdout = std::io::stdout();
    let mut locked = stdout.lock();
    for step in [locked.write_fmt(line), locked.write_all(b"\n")] {
        match step {
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => return,
            Err(_) => return,
            Ok(()) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_named_with_o_is_replaced_whole_and_no_part_is_left() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.json");
        std::fs::write(&path, b"the older, longer answer").unwrap();
        write_bytes(b"[]", Some(&path)).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"[]");
        assert_eq!(names_in(dir.path()), ["out.json"]);

        let taken = dir.path().join("taken");
        std::fs::create_dir(&taken).unwrap();
        assert!(write_bytes(b"x", Some(&taken)).is_err());
        assert_eq!(names_in(dir.path()), ["out.json", "taken"]);
        assert!(names_in(&taken).is_empty());
    }

    #[test]
    fn a_numbered_save_goes_beside_what_is_there_and_never_over_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("someone.jpg"), b"kept").unwrap();
        let (path, _) = create_numbered(dir.path(), "someone", "jpg").unwrap();
        assert_eq!(path.file_name().unwrap(), "someone (2).jpg");
        assert_eq!(
            std::fs::read(dir.path().join("someone.jpg")).unwrap(),
            b"kept"
        );
        assert!(create_numbered(dir.path(), "../x", "jpg").is_err());
    }

    #[test]
    fn a_name_that_cannot_be_a_file_is_refused_rather_than_written() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path();

        for good in ["someone-1", "some.one-12", "a_b.c", "x"] {
            assert!(
                default_path(here, good, "jpg").is_ok(),
                "{good:?} is a name this tool invents"
            );
        }

        for bad in [
            "nul",
            "CON",
            "aux",
            "com1",
            "../escape",
            "a/b",
            "",
            ".hidden",
            "con.x",
            "NUL.a",
            "com3",
            "lpt9",
            "conout$",
            &"x".repeat(200),
        ] {
            assert!(
                default_path(here, bad, "jpg").is_err(),
                "{bad:?} should not become a file name"
            );
        }
        for good in ["someone", "some.one", "some_one", "user123"] {
            assert!(
                default_path(here, good, "jpg").is_ok(),
                "{good:?} should be fine"
            );
        }
    }

    #[test]
    fn the_refusal_does_not_print_the_name_it_is_refusing() {
        let error = default_path(Path::new("."), "gh\u{1b}[2K\u{1b}[A", "jpg")
            .unwrap_err()
            .to_string();
        assert!(!error.contains('\u{1b}'), "{error:?}");
        assert!(error.contains("gh[2K[A"), "{error:?}");
    }

    #[test]
    fn a_finished_file_is_put_under_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("someone-1.7.part");
        std::fs::write(&part, b"the picture").unwrap();

        let placed = place_new(&part, dir.path(), "someone-1", "jpg").unwrap();
        assert_eq!(placed, dir.path().join("someone-1.jpg"));
        assert_eq!(std::fs::read(&placed).unwrap(), b"the picture");
        assert!(!part.exists());
    }

    #[test]
    fn a_name_taken_since_the_look_is_never_written_over() {
        type Placing = fn(&Path, &Path) -> std::io::Result<bool>;
        for (how, place) in [
            ("a link", link_new as Placing),
            ("a claim", claim_and_rename as Placing),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let part = dir.path().join("someone-1.7.part");
            let path = dir.path().join("someone-1.jpg");
            std::fs::write(&part, b"ours").unwrap();

            std::fs::write(&path, b"theirs, made since").unwrap();
            assert!(!place(&part, &path).unwrap(), "{how}");
            assert_eq!(std::fs::read(&path).unwrap(), b"theirs, made since");
            assert_eq!(std::fs::read(&part).unwrap(), b"ours", "{how}");

            std::fs::remove_file(&path).unwrap();
            assert!(place(&part, &path).unwrap(), "{how}");
            assert_eq!(std::fs::read(&path).unwrap(), b"ours", "{how}");
        }
    }

    #[test]
    fn of_several_writers_of_one_name_one_wins_and_none_is_written_over() {
        const WRITERS: usize = 8;
        let dir = tempfile::tempdir().unwrap();
        let start = std::sync::Barrier::new(WRITERS);
        let outcomes: Vec<(usize, Result<PathBuf>)> = std::thread::scope(|scope| {
            let writers: Vec<_> = (0..WRITERS)
                .map(|writer| {
                    let (dir, start) = (dir.path(), &start);
                    scope.spawn(move || {
                        let part = dir.join(format!("someone-1.{writer}.part"));
                        std::fs::write(&part, format!("writer {writer}")).unwrap();
                        start.wait();
                        (writer, place_new(&part, dir, "someone-1", "jpg"))
                    })
                })
                .collect();
            writers.into_iter().map(|w| w.join().unwrap()).collect()
        });

        let won: Vec<usize> = outcomes
            .iter()
            .filter_map(|(writer, placed)| placed.is_ok().then_some(*writer))
            .collect();
        assert_eq!(won.len(), 1, "{outcomes:?}");
        for (_, placed) in outcomes.iter().filter(|(_, placed)| placed.is_err()) {
            let error = placed.as_ref().unwrap_err().to_string();
            assert!(error.contains("already exists"), "{error}");
        }
        assert_eq!(
            std::fs::read_to_string(dir.path().join("someone-1.jpg")).unwrap(),
            format!("writer {}", won[0])
        );
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left.len(), 1, "scratch files were left: {left:?}");
    }

    #[test]
    fn an_existing_file_is_not_overwritten_behind_the_users_back() {
        let dir = tempfile::tempdir().unwrap();

        assert_eq!(
            default_path(dir.path(), "someone", "jpg").unwrap(),
            Path::new("someone.jpg")
        );

        std::fs::write(dir.path().join("someone.jpg"), b"something already here").unwrap();
        let error = default_path(dir.path(), "someone", "jpg")
            .unwrap_err()
            .to_string();
        assert!(error.contains("already exists"), "{error}");
    }
}
