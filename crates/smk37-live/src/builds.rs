use std::path::{Path, PathBuf};
use std::process::Command;

const REPOSITORY: &str = "AnEntrypoint/SMK-420";
const WORKFLOW: &str = "firmware.yml";
const ARTIFACT: &str = "firmware";
const PACKAGE: &str = "package.fwsc";
const SYMBOLS: &str = "symbols.txt";
const GREEN: &str = "green";
const TRIES: u32 = 5;
const PAUSE_BETWEEN_TRIES: std::time::Duration = std::time::Duration::from_secs(5);
const NO_USE_TO_REPEAT: [&str; 3] = ["HTTP 404", "no valid artifacts", "no artifact"];
const SECONDS_TO_ASK: &str = "40";
const SECONDS_TO_FETCH: &str = "600";

pub struct Build { pub name: String, pub package: Vec<u8>, pub symbols: String, pub folder: PathBuf, pub asked_as: String }

pub fn shelf() -> PathBuf {
    let home = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"));
    home.join("smk37")
}

impl Build {
    fn read(package: &Path, name: String, asked_as: String) -> Result<Build, String> {
        let folder = package.parent().map(Path::to_path_buf).unwrap_or_default();
        Ok(Build {
            name,
            package: std::fs::read(package).map_err(|e| format!("{}: {e}", package.display()))?,
            symbols: std::fs::read_to_string(folder.join(SYMBOLS)).unwrap_or_default(),
            folder,
            asked_as,
        })
    }

    pub fn symbol(&self, name: &str) -> Option<u32> {
        self.symbols.lines().map(|l| l.split_whitespace().collect::<Vec<_>>()).find(|w| w.last() == Some(&name)).and_then(|w| u32::from_str_radix(w[0], 16).ok())
    }

    pub fn size_of(&self, name: &str) -> Option<u32> {
        self.symbols.lines().map(|l| l.split_whitespace().collect::<Vec<_>>()).find(|w| w.last() == Some(&name)).and_then(|w| u32::from_str_radix(w.get(w.len().checked_sub(2)?)?, 16).ok())
    }

    pub fn of(asked: Option<&str>) -> Result<Build, String> {
        match asked {
            None => newest_kept().map_or_else(fetch_newest, |run| kept(&run)),
            Some(run) if run.bytes().all(|b| b.is_ascii_digit()) => if place(run).join(PACKAGE).exists() { kept(run) } else { fetch(run, None) },
            Some(path) => {
                let path = PathBuf::from(path);
                let package = if path.is_dir() { path.join(PACKAGE) } else { path };
                Build::read(&package, package.display().to_string(), package.display().to_string())
            }
        }
    }
}

fn place(run: &str) -> PathBuf { shelf().join("firmware").join(run) }

fn kept(run: &str) -> Result<Build, String> {
    let state = if place(run).join(GREEN).exists() { "all tests passed" } else { "not all tests passed" };
    Build::read(&place(run).join(PACKAGE), format!("our firmware, run {run} ({state})"), run.into())
}

fn newest_kept() -> Option<String> {
    let runs = std::fs::read_dir(shelf().join("firmware")).ok()?.filter_map(|f| f.ok()?.file_name().into_string().ok());
    runs.filter(|r| place(r).join(PACKAGE).exists()).filter_map(|r| Some((place(&r).join(GREEN).exists(), r.parse::<u64>().ok()?))).max().map(|(_, run)| run.to_string())
}

fn gh(seconds: &str, arguments: &[&str]) -> Result<String, String> {
    let mut tried = 1;
    let out = loop {
        let out = Command::new("timeout").arg(seconds).arg("gh").args(arguments).output().map_err(|e| format!("gh: {e}"))?;
        if out.status.success() { return Ok(String::from_utf8_lossy(&out.stdout).into_owned()); }
        if tried == TRIES || NO_USE_TO_REPEAT.iter().any(|t| String::from_utf8_lossy(&out.stderr).contains(t)) { break out; }
        tried += 1;
        std::thread::sleep(PAUSE_BETWEEN_TRIES);
    };
    Err(format!("gh {}: {}", arguments[..2.min(arguments.len())].join(" "), String::from_utf8_lossy(&out.stderr).trim()))
}

fn fetch(run: &str, green: Option<bool>) -> Result<Build, String> {
    let green = match green {
        Some(known) => known,
        None => gh(SECONDS_TO_ASK, &["run", "view", run, "-R", REPOSITORY, "--json", "conclusion", "--jq", ".conclusion"])?.trim() == "success",
    };
    let on_the_way = shelf().join("firmware").join(format!("{run}.{}.part", std::process::id()));
    std::fs::create_dir_all(&on_the_way).map_err(|e| format!("{}: {e}", on_the_way.display()))?;
    let got = gh(SECONDS_TO_FETCH, &["run", "download", run, "-R", REPOSITORY, "-n", ARTIFACT, "-D", &on_the_way.to_string_lossy()]);
    if let Err(why) = got {
        let _ = std::fs::remove_dir_all(&on_the_way);
        return Err(why);
    }
    if green { std::fs::write(on_the_way.join(GREEN), "").map_err(|e| e.to_string())?; }
    if !place(run).exists() { std::fs::rename(&on_the_way, place(run)).map_err(|e| e.to_string())?; }
    kept(run)
}

pub fn fetch_newest() -> Result<Build, String> {
    let list = gh(SECONDS_TO_ASK, &["run", "list", "-R", REPOSITORY, "-w", WORKFLOW, "-b", "main", "-L", "30", "--json", "databaseId,conclusion", "--jq", ".[]|select(.conclusion==\"success\" or .conclusion==\"failure\")|\"\\(.databaseId) \\(.conclusion)\""])?;
    let runs: Vec<(&str, bool)> = list.lines().filter_map(|l| l.split_once(' ')).map(|(run, end)| (run, end == "success")).collect();
    let order = runs.iter().filter(|r| r.1).take(1).chain(runs.iter().filter(|r| !r.1).take(4));
    let mut trouble = String::from("no finished build of our firmware was found");
    for (run, green) in order {
        if place(run).join(PACKAGE).exists() { return kept(run); }
        match fetch(run, Some(*green)) { Ok(build) => return Ok(build), Err(why) => trouble = why }
    }
    Err(trouble)
}
