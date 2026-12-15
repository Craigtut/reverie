//! Keep the whole installation together so atomic replacements, temporary
//! records and removal intents inherit the same backup policy.
use device_link::Error;
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::Path,
};

/// Create one private leaf below an existing app directory. Prepare it on
/// every open, including reset, before any trust file is read or written.
pub fn prepare_directory(path: &Path) -> Result<(), Error> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(Error::Store),
    }
    let meta = fs::symlink_metadata(path).map_err(|_| Error::Store)?;
    // SAFETY: geteuid has no preconditions.
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(Error::Store);
    }
    #[cfg(target_vendor = "apple")]
    apple::exclude(path)?;
    Ok(())
}

#[cfg(target_vendor = "apple")]
mod apple {
    use super::*;
    use objc2_foundation::{NSNumber, NSString, NSURL, NSURLIsExcludedFromBackupKey};

    pub(super) fn exclude(path: &Path) -> Result<(), Error> {
        let path = NSString::from_str(path.to_str().ok_or(Error::Store)?);
        let url = NSURL::fileURLWithPath_isDirectory(&path, true);
        let yes = NSNumber::new_bool(true);
        // SAFETY: the key takes a boolean NSNumber.
        unsafe { url.setResourceValue_forKey_error(Some(&yes), NSURLIsExcludedFromBackupKey) }
            .map_err(|_| Error::Store)?;
        // Read through a fresh URL so a cached value cannot mask a failed write.
        let url = NSURL::fileURLWithPath_isDirectory(&path, true);
        let mut value = None;
        // SAFETY: the output accepts any retained Objective-C object.
        unsafe { url.getResourceValue_forKey_error(&mut value, NSURLIsExcludedFromBackupKey) }
            .map_err(|_| Error::Store)?;
        if !value
            .as_deref()
            .and_then(|v| v.downcast_ref::<NSNumber>())
            .is_some_and(|n| n.boolValue())
        {
            return Err(Error::Store);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn only_accepts_a_private_directory() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("device-link");
        prepare_directory(&root).unwrap();
        prepare_directory(&root).unwrap();
        assert_eq!(fs::metadata(&root).unwrap().mode() & 0o777, 0o700);
        let alias = parent.path().join("alias");
        symlink(&root, &alias).unwrap();
        assert!(matches!(prepare_directory(&alias), Err(Error::Store)));
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(prepare_directory(&root), Err(Error::Store)));
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires a Time Machine eligible checkout"]
    fn time_machine_excludes_replacements_but_keeps_the_workspace() {
        fn status(path: &Path) -> String {
            let out = std::process::Command::new("/usr/bin/tmutil")
                .arg("isexcluded")
                .arg(path)
                .output()
                .unwrap();
            assert!(out.status.success());
            String::from_utf8(out.stdout).unwrap()
        }
        // The system temp directory is already excluded, so keep a positive
        // control next to the test directory under the checkout instead.
        let app = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
        let workspace = app.path().join("workspace.sqlite");
        fs::write(&workspace, b"control").unwrap();
        assert!(status(&workspace).starts_with("[Included]"));
        let root = app.path().join("device-link");
        prepare_directory(&root).unwrap();
        let roster = root.join("link-list.v1");
        crate::private_files::replace(&roster, b"first").unwrap();
        crate::private_files::replace(&roster, b"second").unwrap();
        assert!(status(&roster).starts_with("[Excluded]"));
        assert!(status(&workspace).starts_with("[Included]"));
    }
}
