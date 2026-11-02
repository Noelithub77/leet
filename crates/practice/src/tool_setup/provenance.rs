//! Inspect the same selections used by execution and setup.
use std::path::{Path, PathBuf};
use serde::Serialize;
use crate::language::Language;

#[derive(Clone, Debug, Serialize)]
pub struct Tool {
    name: String,
    source: &'static str,
    path: PathBuf,
}
impl Tool {
    pub fn from_path(name: &str, path: PathBuf) -> Self { Self::new(name, path, false) }
    pub fn name(&self) -> &str { &self.name }
    pub fn source(&self) -> &'static str { self.source }
    pub fn path(&self) -> &Path { &self.path }
    pub(crate) fn new(name: &str, path: PathBuf, explicit: bool) -> Self {
        let source = if explicit { "Custom" } else if path.starts_with(super::directory()) { "Leet" }
        else if path.components().any(|part| part.as_os_str().to_str().is_some_and(|part| matches!(part, ".vscode" | ".vscode-insiders" | ".vscode-server" | ".vscode-server-insiders" | "Code" | "Code - Insiders"))) { "VS Code" }
        else if std::env::var_os("VSCODE_EXTENSIONS").is_some_and(|root| path.starts_with(PathBuf::from(root))) { "VS Code" }
        else if dirs::data_dir().is_some_and(|root| path.starts_with(root.join("zed/languages"))) { "Zed" }
        else { "System" };
        Self { name: name.into(), source, path }
    }
}

pub(crate) fn command(name: &str) -> Option<Tool> {
    let explicit = Path::new(name).components().count() > 1;
    let path = if explicit { let path = PathBuf::from(name); path.is_file().then_some(path) }
        else { super::managed_command(std::ffi::OsStr::new(name)).map(|(path, _)| path).or_else(|| super::system::find(name)) }?;
    Some(Tool::new(name, path, explicit))
}

pub(crate) fn server(language: Language) -> Vec<Tool> {
    let Ok((binary, args, name)) = crate::lsp::command(language) else { return Vec::new(); };
    let script = args.first().map(PathBuf::from).filter(|path| path.extension().is_some_and(|extension| extension == "js") && path.is_file());
    let jar = args.windows(2).find(|pair| pair[0] == "-jar").map(|pair| PathBuf::from(&pair[1]));
    if let Some(payload) = jar.or(script) {
        let runtime = if payload.extension().is_some_and(|extension| extension == "jar") { "Java" } else { "Node" };
        vec![Tool::new(&name, payload, false), Tool::new(runtime, binary, false)]
    } else { vec![Tool::new(&name, binary, false)] }
}

pub(crate) fn debugger(language: Language) -> Vec<Tool> {
    if language == Language::Python {
        if let (Some(library), Some(python)) = (super::debug_python_library(), super::debug_python()) {
            return vec![Tool::new("debugpy", library.join("debugpy/__init__.py"), false), Tool::new("Python", python, false)];
        }
    }
    let selection = match language {
        Language::Python => super::debug_python().or_else(|| {
            let path = super::python(&super::directory()); path.is_file().then_some(path)
        }).map(|path| ("debugpy", path)),
        Language::Cpp if !super::ready(language) => super::system::find("gdb").map(|path| ("GDB", path)),
        Language::Cpp | Language::C => super::adapter("codelldb").map(|path| ("CodeLLDB", path)),
        Language::Go => super::adapter("dlv").map(|path| ("Delve", path)),
        Language::Java => super::java_debug_bundle().map(|path| ("Java debug", path)),
    };
    selection.map(|(name, path)| vec![Tool::new(name, path, false)]).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provenance_distinguishes_tool_owners_and_explicit_paths() {
        assert_eq!(Tool::new("python", "/usr/bin/python3".into(), true).source(), "Custom");
        assert_eq!(Tool::from_path("python", "/usr/bin/python3".into()).source(), "System");
        assert_eq!(Tool::from_path("server", "/home/fixture/.vscode/extensions/server/bin/tool".into()).source(), "VS Code");
        assert_eq!(Tool::from_path("server", super::super::directory().join("server")).source(), "Leet");
        if let Some(root) = dirs::data_dir() {
            assert_eq!(Tool::from_path("basedpyright", root.join("zed/languages/basedpyright/server.js")).source(), "Zed");
        }
    }
}
