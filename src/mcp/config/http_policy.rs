use crate::utils::network::{
    OutboundNetworkPolicy, private_ips_override_enabled, validate_url_with_private_access,
};

pub(in crate::mcp) fn http_network_policy() -> OutboundNetworkPolicy {
    if std::env::var("IRONCREW_MCP_ALLOW_LOCALHOST")
        .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
    {
        OutboundNetworkPolicy::AllowLoopback
    } else {
        OutboundNetworkPolicy::PublicOnly
    }
}

/// Validate the URL before registering or connecting to an HTTP MCP server.
pub fn validate_mcp_http_url(url: &str) -> Result<(), String> {
    let allowlist = match std::env::var("IRONCREW_MCP_ALLOWED_HTTP_HOSTS") {
        Ok(value) => Some(value),
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err("IRONCREW_MCP_ALLOWED_HTTP_HOSTS must contain valid UTF-8".into());
        }
    };
    validate_http_host(
        url,
        http_network_policy(),
        private_ips_override_enabled(),
        allowlist.as_deref(),
    )
}

fn validate_http_host(
    url: &str,
    policy: OutboundNetworkPolicy,
    allow_private: bool,
    allowlist: Option<&str>,
) -> Result<(), String> {
    validate_url_with_private_access(url, policy, allow_private).map_err(|error| {
        format!("MCP HTTP URL failed SSRF validation: {error}. Set IRONCREW_MCP_ALLOW_LOCALHOST=1 to allow loopback only.")
    })?;
    let Some(allowlist) = allowlist else {
        return Ok(());
    };
    match allowlist.trim() {
        "" => return Err(
            "IRONCREW_MCP_ALLOWED_HTTP_HOSTS is present but empty; refusing all HTTP MCP servers"
                .into(),
        ),
        "__disabled__" => {
            return Err("HTTP MCP servers are disabled by IRONCREW_MCP_ALLOWED_HTTP_HOSTS".into());
        }
        _ => {}
    }
    let parsed = url::Url::parse(url).map_err(|error| format!("Invalid MCP HTTP URL: {error}"))?;
    let host = parsed.host_str().ok_or("MCP HTTP URL must have a host")?;
    if allowlist
        .split(',')
        .map(str::trim)
        .any(|allowed| allowed.eq_ignore_ascii_case(host))
    {
        Ok(())
    } else {
        Err(format!(
            "MCP HTTP host '{host}' is not in IRONCREW_MCP_ALLOWED_HTTP_HOSTS"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipv6_host_allowlist_does_not_override_address_policy() {
        for host in [
            "[::1]",
            "[fd00::1]",
            "[fe80::1]",
            "[::ffff:7f00:1]",
            "[::ffff:a9fe:a9fe]",
        ] {
            let url = format!("http://{host}/mcp?test-marker=synthetic");
            let err =
                validate_http_host(&url, OutboundNetworkPolicy::PublicOnly, false, Some(host))
                    .expect_err("listing a host must not bypass the IP policy");
            assert!(err.contains("failed SSRF validation"));
            assert!(!err.contains("test-marker"));
        }
    }

    #[test]
    fn ipv6_allowlist_matches_the_canonical_bracketed_host() {
        let url = "http://[0:0:0:0:0:0:0:1]:8000/mcp";
        let policy = OutboundNetworkPolicy::AllowLoopback;
        assert!(validate_http_host(url, policy, false, Some("example.com, [::1]")).is_ok());
        for entry in ["::1", "[::1]:8000", "example.com"] {
            let err = validate_http_host(url, policy, false, Some(entry)).unwrap_err();
            assert!(err.contains("not in IRONCREW_MCP_ALLOWED_HTTP_HOSTS"));
        }
    }
}
