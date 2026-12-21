// Run the product's exact file-action module as a small Windows OS fixture
// before compiling the full Tauri app. There is no mock filesystem here.
#[path = "../../../src-tauri/src/file_actions.rs"]
mod file_actions;

#[cfg(target_os = "windows")]
#[path = "../../../src-tauri/src/windows_streams.rs"]
mod windows_streams;

// Exercise the same read-only Path Bar resolver on Windows, including its
// platform-specific display and drive-relative path rules.
#[path = "../../../src-tauri/src/filesystem.rs"]
mod filesystem;
#[path = "../../../src-tauri/src/path_navigation.rs"]
mod path_navigation;
