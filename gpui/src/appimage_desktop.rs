//! Checked AppImage desktop-entry export, ported from the 1.x implementation.
use std::{io::Write, path::Path};

pub fn supports(path: &Path) -> bool {
    path.to_str()
        .is_some_and(|value| desktop_entry(value).is_ok())
}

pub fn proposed_name(path: &Path) -> Option<String> {
    supports(path).then(|| format!("{}.desktop", path.file_stem().unwrap().to_string_lossy()))
}

fn desktop_entry(source: &str) -> Result<String, String> {
    let path = Path::new(source);
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|name| !name.trim().is_empty())
        .ok_or("The AppImage needs a file name")?;
    if !path.is_absolute()
        || !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("AppImage"))
        || source.contains('=')
        || source.chars().any(char::is_control)
    {
        return Err(
            "Choose an AppImage with an absolute path and no control characters or '='".into(),
        );
    }

    // Desktop-entry string escapes are decoded before Exec quoting. Percent
    // signs are literal, not field codes, and no shell is involved.
    let mut exec = String::new();
    for ch in source.chars() {
        match ch {
            '\\' => exec.push_str(r"\\\\"),
            '"' | '$' | '`' => {
                exec.push_str(r"\\");
                exec.push(ch);
            }
            '%' => exec.push_str("%%"),
            _ => exec.push(ch),
        }
    }
    let name = name.replace('\\', r"\\");
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec=\"{exec}\"\nIcon=application-x-executable\nTerminal=false\n"
    ))
}

fn output_name(name: &str) -> Result<&Path, String> {
    let path = Path::new(name);
    if name.len() > 255
        || name.starts_with('.')
        || !name.ends_with(".desktop")
        || name.contains('/')
        || name.chars().any(char::is_control)
    {
        return Err("Enter a single file name ending in .desktop".into());
    }
    Ok(path)
}

pub fn create(source: &str, target_folder: &Path, name: &str) -> Result<String, String> {
    use crate::{editor_save_as::open_beneath, workspace_paths_linux as paths};
    let data = desktop_entry(source)?;
    let name = output_name(name)?;
    let _source = paths::regular_file(Path::new(source))?;
    let directory = paths::directory(target_folder)?;
    let target_folder = paths::checked_path(&directory, target_folder)?;
    let home = crate::filesystem::home()?;
    if !target_folder.starts_with(&home) {
        paths::verify_write_directory(&directory, &target_folder)?;
    }
    // Create only a new, non-executable file under the checked directory.
    let mut file = open_beneath(
        &directory,
        name,
        libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW,
        0o600,
    )?;
    let output = target_folder.join(name);
    file.write_all(data.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|_| {
            format!(
                "Write incomplete; a partial file may remain at {}",
                output.display()
            )
        })?;
    Ok(output.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_encodes_a_single_literal_executable() {
        let entry = desktop_entry(r#"/home/test/App shelf/Quote "$`\%f.AppImage"#).unwrap();
        assert!(
            entry.lines().any(
                |line| line == r#"Exec="/home/test/App shelf/Quote \\"\\$\\`\\\\%%f.AppImage""#
            ),
            "{entry}"
        );
        assert!(entry.lines().any(|line| line == r#"Name=Quote "$`\\%f"#));
        assert!(entry.contains("Terminal=false\n"));
    }

    #[test]
    fn creates_only_the_selected_new_file() {
        use std::{
            fs,
            os::unix::fs::{PermissionsExt, symlink},
        };
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("wanderer-desktop-{}-{unique}", std::process::id()));
        fs::create_dir(&root).unwrap();
        struct Cleanup<'a>(&'a Path);
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(self.0);
            }
        }
        let _cleanup = Cleanup(&root);
        let source = root.join("Test App.AppImage");
        fs::write(&source, b"not executed").unwrap();
        let destination = root.join("Export folder");
        fs::create_dir(&destination).unwrap();

        let result = create(source.to_str().unwrap(), &destination, "Test App.desktop").unwrap();
        let output = destination.join("Test App.desktop");
        assert_eq!(Path::new(&result), output);
        let expected = fs::read_to_string(&output).unwrap();
        assert_eq!(expected, desktop_entry(source.to_str().unwrap()).unwrap());
        assert_eq!(
            fs::metadata(&output).unwrap().permissions().mode() & 0o111,
            0
        );
        assert!(create(source.to_str().unwrap(), &destination, "Test App.desktop").is_err());
        assert_eq!(fs::read_to_string(&output).unwrap(), expected);
        symlink(&source, destination.join("Link.desktop")).unwrap();
        assert!(create(source.to_str().unwrap(), &destination, "Link.desktop").is_err());
        let linked_destination = root.join("Link to export folder");
        symlink(&destination, &linked_destination).unwrap();
        assert!(
            create(
                source.to_str().unwrap(),
                &linked_destination,
                "Other.desktop"
            )
            .is_err()
        );
        assert_eq!(fs::read(&source).unwrap(), b"not executed");
    }

    #[test]
    fn refuses_paths_and_names_that_cannot_be_written_safely() {
        for input in [
            "./test.AppImage",
            "/tmp/a=b.AppImage",
            "/tmp/Bad\nName.AppImage",
            "/tmp/test.zip",
        ] {
            assert!(desktop_entry(input).is_err(), "{input}");
        }
        for input in [
            "../test.desktop",
            "/tmp/test.desktop",
            ".desktop",
            "test.sh",
        ] {
            assert!(output_name(input).is_err(), "{input}");
        }
        assert!(output_name("Test App.desktop").is_ok());
    }
}
