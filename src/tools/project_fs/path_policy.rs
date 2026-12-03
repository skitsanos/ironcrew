use std::path::{Component, Path};

const FORBIDDEN_SOURCE_EXTENSIONS: &[&str] =
    &["lua", "sh", "bash", "zsh", "fish", "py", "js", "ts", "rs"];

pub(crate) fn validate_relative(path: &Path) -> std::io::Result<()> {
    if path.as_os_str().is_empty()
        || path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir
                    | Component::RootDir
                    | Component::Prefix(_)
                    | Component::CurDir
            )
        })
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "path must be a non-empty project-relative path without traversal",
        ));
    }
    Ok(())
}

/// Deny common credential, state, and VCS paths from every agent-facing read
/// primitive. This is a hard floor: prompt-injected agents must not bypass the
/// env allowlist by reading the flow's `.env` or persisted run state directly.
pub(crate) fn validate_agent_read_path(path: &Path) -> std::io::Result<()> {
    validate_relative(path)?;
    for component in path.components() {
        let Component::Normal(component) = component else {
            continue;
        };
        let name = component.to_string_lossy().to_ascii_lowercase();
        let sensitive_name = name == ".env"
            || name.starts_with(".env.")
            || matches!(
                name.as_str(),
                ".ironcrew"
                    | ".git"
                    | ".ssh"
                    | ".aws"
                    | ".azure"
                    | ".kube"
                    | ".docker"
                    | ".npmrc"
                    | ".pypirc"
                    | ".netrc"
                    | "credentials"
                    | "credentials.json"
                    | "secrets"
                    | "secrets.json"
                    | "id_rsa"
                    | "id_ed25519"
            )
            || name.starts_with("credentials.")
            || name.starts_with("secrets.")
            || ["pem", "key", "p12", "pfx", "jks", "kdbx"]
                .iter()
                .any(|extension| name.ends_with(&format!(".{extension}")));
        if sensitive_name {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "agent access to sensitive credential/state paths is denied",
            ));
        }
    }
    Ok(())
}

/// Refuse sensitive paths and any dot-prefixed component, along with
/// extensionless, source, and executable files. Tools may further restrict
/// the data extensions this shared write policy allows.
pub(crate) fn validate_agent_write_path(path: &Path) -> std::io::Result<()> {
    validate_agent_read_path(path)?;
    if path.components().any(|component| match component {
        Component::Normal(name) => name.as_encoded_bytes().starts_with(b"."),
        _ => false,
    }) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "dot-prefixed path components are not writable",
        ));
    }
    #[cfg(windows)]
    if path.components().any(|component| match component {
        Component::Normal(name) => {
            let bytes = name.as_encoded_bytes();
            bytes.contains(&b':') || matches!(bytes.last(), Some(b'.' | b' '))
        }
        _ => false,
    }) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "ambiguous Windows path components are not writable",
        ));
    }
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| !extension.is_empty());
    let Some(extension) = extension else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "extensionless and hidden control files are not writable",
        ));
    };
    if FORBIDDEN_SOURCE_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("executable/source extension '.{extension}' is not writable"),
        ));
    }
    Ok(())
}
