//! Capability-scoped filesystem primitives used by project file tools.
//!
//! All path resolution happens relative to an already-open directory handle.
//! `cap-std` keeps symlink resolution beneath that handle, so swapping a path
//! component cannot redirect an operation to an ambient host path.

use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use cap_std::ambient_authority;
#[cfg(any(unix, windows))]
use cap_std::fs::OpenOptionsExt;
use cap_std::fs::{Dir, File, OpenOptions};

mod path_policy;
pub(crate) use path_policy::{
    validate_agent_read_path, validate_agent_write_path, validate_relative,
};

pub(crate) fn bounded_env_usize(name: &str, default: usize, hard_max: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .map(|value| value.min(hard_max))
        .unwrap_or(default.min(hard_max))
}

pub(crate) fn open_root(base_dir: Option<&Path>) -> std::io::Result<Dir> {
    Dir::open_ambient_dir(
        base_dir.unwrap_or_else(|| Path::new(".")),
        ambient_authority(),
    )
}

fn read_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true);
    // Opening a FIFO for reading would otherwise wait indefinitely before we
    // could inspect its type. Non-blocking open lets us reject it below.
    options._cap_fs_ext_nonblock(true);
    #[cfg(unix)]
    options.custom_flags(nix::libc::O_NOFOLLOW);
    options
}

fn symlink_read_error() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "agent reads do not follow symbolic links",
    )
}

/// Open a project-relative regular file without following a symlink in any
/// path component.
///
/// Each parent is opened relative to the preceding directory handle. On Unix,
/// `O_NOFOLLOW` makes the metadata-check/open sequence safe against a symlink
/// swap; `O_DIRECTORY` also guarantees that only a directory handle can become
/// the capability for the next component.
fn open_read_file_no_symlinks(root: &Dir, path: &Path) -> std::io::Result<File> {
    validate_relative(path)?;
    let components: Vec<_> = path.components().collect();
    let (file_component, parent_components) = components.split_last().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no file name")
    })?;
    let Component::Normal(file_name) = file_component else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "path contains an unsupported component",
        ));
    };

    let mut directory = root.try_clone()?;
    for component in parent_components {
        let Component::Normal(name) = component else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "path contains an unsupported component",
            ));
        };
        let metadata = directory.symlink_metadata(name)?;
        if metadata.file_type().is_symlink() {
            return Err(symlink_read_error());
        }
        if !metadata.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "a parent path component is not a directory",
            ));
        }

        #[cfg(unix)]
        {
            let mut options = OpenOptions::new();
            options.read(true).custom_flags(
                nix::libc::O_NOFOLLOW | nix::libc::O_DIRECTORY | nix::libc::O_NONBLOCK,
            );
            let opened = directory.open_with(name, &options)?;
            if !opened.metadata()?.is_dir() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "a parent path component is not a directory",
                ));
            }
            directory = Dir::from_std_file(opened.into_std());
        }
        #[cfg(not(unix))]
        {
            // cap-std still confines this open beneath `directory`; the
            // metadata checks reject stable symlinks on platforms without
            // Unix's O_NOFOLLOW.
            directory = directory.open_dir(name)?;
            if !directory.dir_metadata()?.is_dir() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "a parent path component is not a directory",
                ));
            }
        }
    }

    let metadata = directory.symlink_metadata(file_name)?;
    if metadata.file_type().is_symlink() {
        return Err(symlink_read_error());
    }

    let options = read_options();
    let file = directory.open_with(file_name, &options)?;
    if file.metadata()?.file_type().is_symlink() {
        return Err(symlink_read_error());
    }
    Ok(file)
}

pub(crate) fn read_utf8_bounded(
    root: &Dir,
    path: &Path,
    max_bytes: usize,
) -> std::io::Result<String> {
    let bytes = read_bytes_bounded(root, path, max_bytes)?;
    String::from_utf8(bytes).map_err(|error| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("file is not valid UTF-8: {error}"),
        )
    })
}

pub(crate) fn read_bytes_bounded(
    root: &Dir,
    path: &Path,
    max_bytes: usize,
) -> std::io::Result<Vec<u8>> {
    let mut file = open_read_file_no_symlinks(root, path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "target is not a regular file",
        ));
    }
    if metadata.len() > max_bytes as u64 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::FileTooLarge,
            format!("file is {} bytes, limit is {max_bytes}", metadata.len()),
        ));
    }

    let mut bytes = Vec::with_capacity((metadata.len() as usize).min(max_bytes));
    std::io::Read::by_ref(&mut file)
        .take(max_bytes as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::FileTooLarge,
            format!("file grew beyond the {max_bytes}-byte limit while reading"),
        ));
    }
    Ok(bytes)
}

#[cfg(unix)]
fn sync_directory(directory: &Dir) -> std::io::Result<()> {
    // cap-std deliberately opens directory capabilities with O_PATH on Linux.
    // O_PATH descriptors are valid for openat-style confinement but fsync(2)
    // rejects them with EBADF. Reopen `.` beneath the capability as a real
    // read-only directory descriptor before flushing the rename.
    let mut options = OpenOptions::new();
    options
        .read(true)
        .custom_flags(nix::libc::O_DIRECTORY | nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC);
    directory.open_with(".", &options)?.sync_all()
}

#[cfg(not(unix))]
fn sync_directory(directory: &Dir) -> std::io::Result<()> {
    directory.try_clone()?.into_std_file().sync_all()
}

// Open exactly one directory component, refusing a symlink even when its
// destination stays within the root. Otherwise an alias could hide a protected
// path name from the write policy.
fn open_write_directory(directory: &Dir, name: &std::ffi::OsStr) -> std::io::Result<Dir> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_DIRECTORY | nix::libc::O_NONBLOCK);
    #[cfg(windows)]
    {
        use cap_std::fs::MetadataExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        const FILE_SHARE_READ_WRITE: u32 = 0x0003;
        options
            ._cap_fs_ext_maybe_dir(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ_WRITE);
        let opened = directory.open_with(name, &options)?;
        let metadata = opened.metadata()?;
        if metadata.is_dir() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
            return Ok(Dir::from_std_file(opened.into_std()));
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "write parents must be regular directories",
        ))
    }
    #[cfg(unix)]
    {
        let opened = directory.open_with(name, &options)?;
        Ok(Dir::from_std_file(opened.into_std()))
    }
}

pub(crate) fn atomic_write(root: &Dir, path: &Path, content: &[u8]) -> std::io::Result<()> {
    validate_agent_write_path(path)?;
    let mut parent = root.try_clone()?;
    for component in path.parent().unwrap_or_else(|| Path::new("")).components() {
        let Component::Normal(name) = component else {
            unreachable!("write path was validated as project-relative");
        };
        parent = match open_write_directory(&parent, name) {
            Ok(directory) => directory,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match parent.create_dir(name) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error),
                }
                open_write_directory(&parent, name)?
            }
            Err(error) => return Err(error),
        };
    }
    let file_name = path
        .file_name()
        .expect("validated write path has a filename");

    match parent.symlink_metadata(file_name) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "refusing to replace a symbolic link",
            ));
        }
        Ok(metadata) if !metadata.is_file() => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "target is not a regular file",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    let temporary = PathBuf::from(format!(".ironcrew-write-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = parent.open_with(&temporary, &options)?;
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        parent.rename(&temporary, &parent, file_name)?;
        sync_directory(&parent)?;
        Ok(())
    })();

    if result.is_err() {
        let _ = parent.remove_file(&temporary);
    }
    result
}

pub(crate) fn collect_regular_files(
    root: &Dir,
    max_entries: usize,
) -> std::io::Result<(Vec<PathBuf>, bool)> {
    let mut pending = vec![(root.try_clone()?, PathBuf::new())];
    let mut files = Vec::new();
    let mut scanned = 0usize;

    while let Some((directory, prefix)) = pending.pop() {
        for entry in directory.entries()? {
            let entry = entry?;
            scanned += 1;
            if scanned > max_entries {
                return Ok((files, true));
            }

            let name = entry.file_name();
            let relative = prefix.join(&name);
            if validate_agent_read_path(&relative).is_err() {
                continue;
            }
            let file_type = entry.file_type()?;
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                if let Ok(child) = entry.open_dir() {
                    pending.push((child, relative));
                }
            } else if file_type.is_file() {
                files.push(relative);
            }
        }
    }
    Ok((files, false))
}
