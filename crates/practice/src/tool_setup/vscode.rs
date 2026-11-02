//! Discover standalone servers in known VS Code layouts; never load extension code.
use std::path::{Path, PathBuf};
use crate::language::Language;

type Server = (PathBuf, Vec<String>, String);

pub(super) fn server(language: Language) -> Option<Server> {
    let home = dirs::home_dir()?;
    let extensions = extension_roots();
    let mut storage = Vec::new();
    if let Some(config) = dirs::config_dir() {
        for product in ["Code", "Code - Insiders"] { storage.push(config.join(product).join("User/globalStorage")); }
    }
    for product in [".vscode-server", ".vscode-server-insiders"] {
        storage.push(home.join(product).join("data/User/globalStorage"));
    }
    discover(language, &extensions, &storage)
}

fn extension_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(path) = std::env::var_os("VSCODE_EXTENSIONS") { roots.push(path.into()); }
    if let Some(home) = dirs::home_dir() {
        roots.extend([".vscode", ".vscode-insiders", ".vscode-server", ".vscode-server-insiders"].map(|product| home.join(product).join("extensions")));
    }
    roots
}

fn children(root: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::fs::read_dir(root).into_iter().flatten().filter_map(Result::ok)
        .map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
    paths.sort();
    paths.reverse();
    paths
}

fn binary(path: &Path) -> bool {
    if !path.is_file() { return false; }
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        if !path.metadata().is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0) { return false; }
    }
    true
}

fn native(path: PathBuf, name: &str, args: &[&str]) -> Option<Server> {
    binary(&path).then(|| (path, args.iter().map(|arg| (*arg).into()).collect(), name.into()))
}

fn discover(language: Language, extensions: &[PathBuf], storage: &[PathBuf]) -> Option<Server> {
    let suffix = std::env::consts::EXE_SUFFIX;
    if matches!(language, Language::Cpp | Language::C) {
        for root in storage {
            for version in children(&root.join("llvm-vs-code-extensions.vscode-clangd/install")) {
                for distribution in children(&version) {
                    if let Some(server) = native(distribution.join(format!("bin/clangd{suffix}")), "clangd", &["--background-index"]) { return Some(server); }
                }
            }
        }
    }
    for root in extensions {
        for extension in children(root) {
            let Some(name) = extension.file_name().and_then(|name| name.to_str()) else { continue; };
            match language {
                Language::Python if name.starts_with("detachhead.basedpyright-") || name.starts_with("ms-pyright.pyright-") => {
                    let node = super::system::find("node");
                    if let Some(node) = node {
                        for relative in ["dist/pyright-langserver.js", "dist/server.js", "server/server.bundle.js"] {
                            let script = extension.join(relative);
                            if script.is_file() {
                                let name = if name.starts_with("detachhead.") { "basedpyright" } else { "pyright" };
                                return Some((node, vec![script.to_string_lossy().into_owned(), "--stdio".into()], name.into()));
                            }
                        }
                    }
                }
                Language::Go if name.starts_with("golang.go-") => {
                    if let Some(server) = native(extension.join(format!("bin/gopls{suffix}")), "gopls", &[]) { return Some(server); }
                }
                Language::Java if name.starts_with("redhat.java-") => {
                    let runtime = children(&extension.join("jre")).into_iter().flat_map(|root| {
                        [root.join(format!("bin/java{suffix}")), root.join(format!("Contents/Home/bin/java{suffix}"))]
                    }).find(|path| binary(path)).or_else(|| {
                        if let Some(path) = super::server_java() { return Some(path); }
                        let path = super::java_home(&super::directory()).join(format!("bin/java{suffix}"));
                        binary(&path).then_some(path)
                    });
                    if let Some(runtime) = runtime {
                        if let Some(server) = super::java_server(&extension.join("server"), runtime) { return Some(server); }
                    }
                }
                _ => {}
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(path: &Path, executable: bool) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "fixture").unwrap();
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(if executable { 0o755 } else { 0o644 })).unwrap();
        }
        let _ = executable;
    }
    #[test]
    fn clangd_storage_is_shared_by_c_and_cpp_and_removed_servers_fall_back() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(format!("llvm-vs-code-extensions.vscode-clangd/install/21/clangd_21/bin/clangd{}", std::env::consts::EXE_SUFFIX));
        file(&path, true);
        for language in [Language::C, Language::Cpp] {
            let server = discover(language, &[], &[root.path().into()]).unwrap();
            assert_eq!(server.0, path);
            assert_eq!(server.1, ["--background-index"]);
        }
        std::fs::remove_file(path).unwrap();
        assert!(discover(Language::Cpp, &[], &[root.path().into()]).is_none());
    }
    #[test]
    fn java_requires_a_launcher_config_and_runtime() {
        let root = tempfile::tempdir().unwrap();
        let extension = root.path().join("redhat.java-1.0");
        let runtime = extension.join(format!("jre/current/bin/java{}", std::env::consts::EXE_SUFFIX));
        file(&runtime, true);
        file(&extension.join("server/plugins/org.eclipse.equinox.launcher_1.jar"), false);
        let config = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => "config_mac_arm", ("linux", "aarch64") => "config_linux_arm",
            ("windows", _) => "config_win", ("macos", _) => "config_mac", _ => "config_linux",
        };
        assert!(discover(Language::Java, &[root.path().into()], &[]).is_none());
        std::fs::create_dir_all(extension.join("server").join(config)).unwrap();
        let server = discover(Language::Java, &[root.path().into()], &[]).unwrap();
        assert_eq!(server.0, runtime);
        assert!(server.1.iter().any(|arg| arg.ends_with("org.eclipse.equinox.launcher_1.jar")));
    }
    #[test]
    fn incomplete_extensions_do_not_hide_valid_servers() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("golang.go-9.0")).unwrap();
        let path = root.path().join(format!("golang.go-1.0/bin/gopls{}", std::env::consts::EXE_SUFFIX));
        file(&path, true);
        assert_eq!(discover(Language::Go, &[root.path().into()], &[]).unwrap().0, path);
        assert!(discover(Language::Java, &[root.path().into()], &[]).is_none());
    }
}

pub(super) fn tool(relative: &str, prefix: &str) -> Option<PathBuf> {
    for root in extension_roots() {
        for extension in children(&root) {
            if extension.file_name().is_some_and(|name| name.to_string_lossy().starts_with(prefix)) {
                let path = extension.join(relative);
                if path.is_file() { return Some(path); }
            }
        }
    }
    None
}

pub(super) fn java_debug_bundle() -> Option<PathBuf> {
    for root in extension_roots() {
        for extension in children(&root) {
            if !extension.file_name().is_some_and(|name| name.to_string_lossy().starts_with("vscjava.vscode-java-debug-")) { continue; }
            if let Ok(entries) = std::fs::read_dir(extension.join("server")) {
                if let Some(path) = entries.filter_map(Result::ok).map(|entry| entry.path()).find(|path| path.is_file() && path.file_name().is_some_and(|name| {
                    let name = name.to_string_lossy(); name.starts_with("com.microsoft.java.debug.plugin-") && name.ends_with(".jar")
                })) { return Some(path); }
            }
        }
    }
    None
}
