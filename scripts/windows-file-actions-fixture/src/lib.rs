// Run the product's exact file-action module as a small Windows OS fixture
// before compiling the full Tauri app. There is no mock filesystem here.
#[path = "../../../src-tauri/src/file_actions.rs"]
mod file_actions;
