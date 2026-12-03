use super::*;

const NON_PUBLIC_IPV6_URLS: [&str; 5] = [
    "http://[::1]/",
    "http://[fd00::1]/",
    "http://[fe80::1]/",
    "http://[::ffff:127.0.0.1]/",
    "http://[::ffff:169.254.169.254]/",
];

fn v4(value: &str) -> IpAddr {
    IpAddr::V4(value.parse().expect("valid test IPv4"))
}

fn v6(value: &str) -> IpAddr {
    IpAddr::V6(value.parse().expect("valid test IPv6"))
}

#[test]
fn blocks_private_reserved_and_documentation_ipv4() {
    for ip in [
        "0.0.0.1",
        "10.0.0.1",
        "100.64.0.1",
        "127.0.0.1",
        "169.254.169.254",
        "172.31.255.255",
        "192.0.0.8",
        "192.0.2.1",
        "192.168.1.1",
        "198.18.0.1",
        "198.51.100.1",
        "203.0.113.1",
        "224.0.0.1",
        "255.255.255.255",
    ] {
        assert!(
            check_ip(v4(ip), OutboundNetworkPolicy::PublicOnly).is_err(),
            "expected {ip} to be blocked"
        );
    }
}

#[test]
fn allows_public_ipv4() {
    for ip in ["8.8.8.8", "1.1.1.1", "93.184.216.34"] {
        assert!(
            check_ip(v4(ip), OutboundNetworkPolicy::PublicOnly).is_ok(),
            "expected {ip} to be allowed"
        );
    }
}

#[test]
fn blocks_private_reserved_and_documentation_ipv6() {
    for ip in [
        "::1",
        "::",
        "64:ff9b:1::1",
        "100::1",
        "2001::1",
        "2001:2::1",
        "2001:db8::1",
        "3fff::1",
        "5f00::1",
        "fc00::1",
        "fd12:3456::1",
        "fe80::1",
        "fec0::1",
        "ff02::1",
    ] {
        assert!(
            check_ip(v6(ip), OutboundNetworkPolicy::PublicOnly).is_err(),
            "expected {ip} to be blocked"
        );
    }
}

#[test]
fn blocks_embedded_private_ipv4_but_allows_public_nat64() {
    assert!(check_ip(v6("::ffff:127.0.0.1"), OutboundNetworkPolicy::PublicOnly).is_err());
    assert!(check_ip(v6("64:ff9b::a00:1"), OutboundNetworkPolicy::PublicOnly).is_err());
    assert!(check_ip(v6("64:ff9b::808:808"), OutboundNetworkPolicy::PublicOnly).is_ok());
}

#[test]
fn loopback_only_policy_does_not_allow_other_private_ranges() {
    assert!(check_ip(v4("127.0.0.1"), OutboundNetworkPolicy::AllowLoopback).is_ok());
    assert!(check_ip(v6("::1"), OutboundNetworkPolicy::AllowLoopback).is_ok());
    assert!(check_ip(v4("10.0.0.1"), OutboundNetworkPolicy::AllowLoopback).is_err());
    assert!(check_ip(v6("fd00::1"), OutboundNetworkPolicy::AllowLoopback).is_err());
}

#[test]
fn rejects_bad_scheme_and_defers_hostname_resolution() {
    assert!(validate_url_not_private("file:///etc/passwd").is_err());
    assert!(validate_url_not_private("http://definitely-not-a-real-host.invalid/").is_ok());
}

#[test]
fn ipv6_url_literals_follow_the_same_policy_as_addresses() {
    for (url, public, with_loopback) in [
        ("http://[::1]/", false, true),
        ("http://[fd00::1]/", false, false),
        ("http://[fe80::1]/", false, false),
        ("http://[::ffff:127.0.0.1]/", false, true),
        ("http://[::ffff:169.254.169.254]/", false, false),
        ("https://[2606:4700:4700::1111]/", true, true),
    ] {
        assert_eq!(
            validate_url_with_private_access(url, OutboundNetworkPolicy::PublicOnly, false).is_ok(),
            public,
            "public-only policy for {url}"
        );
        assert_eq!(
            validate_url_with_private_access(url, OutboundNetworkPolicy::AllowLoopback, false)
                .is_ok(),
            with_loopback,
            "loopback opt-in for {url}"
        );
    }
}

#[test]
fn both_redirect_policies_recheck_ipv6_even_for_same_origin() {
    for url in NON_PUBLIC_IPV6_URLS {
        let target = url::Url::parse(url).unwrap();
        for require_same_origin in [false, true] {
            let error = super::redirect::validate_redirect(
                &target,
                std::slice::from_ref(&target),
                OutboundNetworkPolicy::PublicOnly,
                false,
                require_same_origin,
            )
            .expect_err("redirects must honor the address policy");
            assert!(error.contains("private/internal IP"), "{error}");
        }
    }
}

#[tokio::test]
async fn lua_http_and_web_scrape_deny_non_public_ipv6_before_fetch() {
    use crate::lua::sandbox::create_crew_lua_with_policy;
    use crate::tools::{
        Tool, ToolCallContext, runtime_policy::LuaVmPolicy, web_scrape::WebScrapeTool,
    };

    let vm = create_crew_lua_with_policy(Vec::new(), LuaVmPolicy::for_test(8_192, false)).unwrap();
    let http: mlua::Table = vm.globals().get("http").unwrap();
    let get: mlua::Function = http.get("get").unwrap();
    let scrape = WebScrapeTool::with_policy_for_test(None, 8_192, false);
    for url in NON_PUBLIC_IPV6_URLS {
        let lua_error = get.call_async::<mlua::Table>(url).await.unwrap_err();
        assert!(lua_error.to_string().contains("SSRF blocked"));
        let scrape_error = scrape
            .execute(serde_json::json!({"url": url}), &ToolCallContext::default())
            .await
            .unwrap_err();
        assert!(scrape_error.to_string().contains("private/internal IP"));
    }
}

#[tokio::test]
async fn http_request_does_not_connect_to_a_local_ipv6_listener() {
    use crate::tools::{Tool, ToolCallContext, http_request::HttpRequestTool};

    let listener = std::net::TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let error = HttpRequestTool::with_policy_for_test(8_192, false)
        .execute(
            serde_json::json!({"url": url, "method": "GET", "timeout_secs": 1}),
            &ToolCallContext::default(),
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("private/internal IP"));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn redirect_targets_are_validated_with_the_selected_policy() {
    assert!(
        validate_url_with_policy(
            "http://127.0.0.1/metadata",
            OutboundNetworkPolicy::PublicOnly
        )
        .is_err()
    );
    assert!(
        validate_url_with_policy(
            "http://127.0.0.1/local-mcp",
            OutboundNetworkPolicy::AllowLoopback
        )
        .is_ok()
    );
}

#[test]
fn allows_public_ipv6() {
    assert!(
        check_ip(
            v6("2606:4700:4700::1111"),
            OutboundNetworkPolicy::PublicOnly
        )
        .is_ok()
    );
}

#[tokio::test]
async fn connection_resolver_fails_closed_for_private_and_missing_names() {
    let private = SafeDnsResolver::default()
        .resolve("localhost".parse().expect("valid DNS name"))
        .await;
    assert!(
        private.is_err(),
        "public-only resolver must reject loopback"
    );

    let missing = SafeDnsResolver::default()
        .resolve(
            "definitely-not-a-real-host.invalid"
                .parse()
                .expect("valid DNS name"),
        )
        .await;
    assert!(missing.is_err(), "DNS failures must not fail open");
}
