//! Existing host tools. Probes are bounded and never install packages.
use std::{path::{Path, PathBuf}, process::{Command, Stdio}, time::{Duration, Instant}};

fn directories() -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if let Some(home) = dirs::home_dir() {
        paths.extend([home.join(".local/bin"), home.join("go/bin"), home.join(".cargo/bin")]);
    }
    for variable in ["JAVA_HOME", "GOPATH"] {
        if let Some(root) = std::env::var_os(variable) { paths.push(PathBuf::from(root).join("bin")); }
    }
    if let Some(root) = std::env::var_os("GOBIN") { paths.push(root.into()); }
    #[cfg(unix)] paths.extend([PathBuf::from("/usr/local/bin"), PathBuf::from("/usr/bin"), PathBuf::from("/opt/homebrew/bin")]);
    paths
}

pub(super) fn find(name: &str) -> Option<PathBuf> { find_in(name, &directories()) }

fn find_in(name: &str, paths: &[PathBuf]) -> Option<PathBuf> { candidates_in(name, paths).into_iter().next() }

fn candidates_in(name: &str, paths: &[PathBuf]) -> Vec<PathBuf> {
    paths.iter().filter(|path| path.is_absolute()).flat_map(|directory| {
        let suffixes: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat", ""] } else { &[""] };
        suffixes.iter().filter_map(move |suffix| {
            let path = directory.join(format!("{name}{suffix}"));
            if !path.is_file() { return None; }
            #[cfg(unix)] {
                use std::os::unix::fs::PermissionsExt;
                if !path.metadata().is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0) { return None; }
            }
            Some(path)
        })
    }).collect()
}

pub(super) fn probe(path: &Path, args: &[&str]) -> Option<String> {
    type Key = (PathBuf, Vec<String>, Option<std::time::SystemTime>, u64);
    type Entry = (Instant, Option<String>);
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<Key, Entry>>> = std::sync::OnceLock::new();
    let metadata = path.metadata().ok()?;
    let key = (path.into(), args.iter().map(|arg| (*arg).into()).collect(), metadata.modified().ok(), metadata.len());
    let cache = CACHE.get_or_init(Default::default);
    if let Some((checked, result)) = cache.lock().ok()?.get(&key) {
        if checked.elapsed() < Duration::from_secs(10) { return result.clone(); }
    }
    let result = probe_uncached(path, args);
    let mut entries = cache.lock().ok()?;
    if entries.len() >= 128 { entries.clear(); }
    entries.insert(key, (Instant::now(), result.clone()));
    result
}

fn probe_uncached(path: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new(path);
    crate::background_process::hide_console(&mut command);
    let mut child = command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < Duration::from_secs(3) => std::thread::sleep(Duration::from_millis(20)),
            _ => { let _ = child.kill(); let _ = child.wait(); return None; }
        }
    }
    let output = child.wait_with_output().ok()?;
    if !output.status.success() { return None; }
    Some(String::from_utf8_lossy(if output.stdout.is_empty() { &output.stderr } else { &output.stdout }).into_owned())
}

// Recheck compatibility briefly after upgrades; cached probes keep command selection cheap.
pub(super) fn runtime(name: &str) -> Option<PathBuf> {
    let names: &[&str] = match name { "python" | "python3" => &["python3", "python"], "g++" => &["g++", "clang++"], "gcc" => &["gcc", "clang"], _ => &[name] };
    let paths = directories();
    names.iter().flat_map(|name| candidates_in(name, &paths).into_iter().map(move |path| (*name, path))).find_map(|(name, path)| {
        if matches!(name, "g++" | "clang++" | "gcc" | "clang") {
            let cpp = matches!(name, "g++" | "clang++");
            let args = [if cpp { "-std=c++20" } else { "-std=c17" }, "-x", if cpp { "c++" } else { "c" }, "-fsyntax-only", "-"];
            return probe(&path, &args).map(|_| path);
        }
        if matches!(name, "java" | "javac") {
            let bin = path.parent()?;
            let java = bin.join(format!("java{}", std::env::consts::EXE_SUFFIX));
            let javac = bin.join(format!("javac{}", std::env::consts::EXE_SUFFIX));
            let runtime_major = crate::toolchain::java_major(&probe(&java, &["-version"])?)?;
            let compiler_major = crate::toolchain::java_major(&probe(&javac, &["-version"])?)?;
            return (compiler_major >= 21 && runtime_major >= compiler_major).then_some(path);
        }
        if matches!(name, "python" | "python3" | "go") {
            let args: &[&str] = match name { "java" | "javac" => &["-version"], "go" => &["version"], _ => &["--version"] };
            let valid = probe(&path, args).is_some_and(|version| match name {
                "python" | "python3" => version.starts_with("Python 3."),
                "java" | "javac" => crate::toolchain::java_major(&version).is_some_and(|major| major >= 21),
                "go" => version.contains("go1."), _ => false,
            });
            return valid.then_some(path);
        }
        Some(path)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lookup_preserves_search_order() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("first");
        let second = root.path().join("second");
        for directory in [&first, &second] {
            std::fs::create_dir(directory).unwrap();
            let path = directory.join(format!("tool{}", std::env::consts::EXE_SUFFIX));
            std::fs::write(&path, "fixture").unwrap();
            #[cfg(unix)] {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        assert_eq!(find_in("tool", &[first.clone(), second.clone()]), Some(first.join(format!("tool{}", std::env::consts::EXE_SUFFIX))));
        assert_eq!(find_in("tool", &[second.clone(), first]), Some(second.join(format!("tool{}", std::env::consts::EXE_SUFFIX))));
    }
    #[test]
    fn lookup_ignores_relative_directories_and_non_executable_files() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(format!("compiler{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&path, "fixture").unwrap();
        assert!(find_in("compiler", &[PathBuf::from(".")]).is_none());
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            assert!(find_in("compiler", &[root.path().into()]).is_none());
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(find_in("compiler", &[root.path().into()]), Some(path));
    }
}
