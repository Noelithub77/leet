[chosen] Prefer compatible existing tools by default: explicit user paths, system tools, VS Code extension tools, private Leet tools, then downloads for missing components. Preserve the existing Zed BasedPyright fallback.

[chosen] Show selected sources in Setup details, with exact executable or payload paths in tooltips. Report server payloads and runtimes separately when they have different owners.

Completed selection, component download skipping, environment preservation, provenance, and documentation. Added source/search-order regressions, installer download-skip coverage, and a real Unix system-Python bootstrap regression.

Verification: workspace Rust tests passed (293 passed, 25 ignored); final source-classification changes passed all 10 focused tool-setup tests; six offline installer regressions passed; the native Setup fixture passed with rendered screenshots and real pointer navigation/retry checks. Read-only operator selection confirms system, VS Code, and Zed sources on this machine. `./ops check --json` exits 1 on pre-existing em-dash copy-guard violations in unrelated and vendored files. No installed release, live desktop, or native Windows/macOS verification was performed.
