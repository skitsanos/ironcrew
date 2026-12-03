use url::Url;

use super::{OutboundNetworkPolicy, validate_url_with_private_access};

pub(super) fn validate_redirect(
    target: &Url,
    previous: &[Url],
    policy: OutboundNetworkPolicy,
    allow_private: bool,
    require_same_origin: bool,
) -> Result<(), String> {
    if previous.len() >= 10 {
        return Err("too many redirects (max 10)".to_owned());
    }
    if require_same_origin {
        let origin = previous
            .first()
            .ok_or("redirect without an originating URL")?;
        if target.scheme() != origin.scheme()
            || target.host() != origin.host()
            || target.port_or_known_default() != origin.port_or_known_default()
        {
            return Err(
                "refusing to follow a cross-origin redirect on a request carrying credentials"
                    .to_owned(),
            );
        }
    }
    validate_url_with_private_access(target.as_str(), policy, allow_private)
}

fn redirect_policy(
    policy: OutboundNetworkPolicy,
    allow_private: bool,
    require_same_origin: bool,
) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        match validate_redirect(
            attempt.url(),
            attempt.previous(),
            policy,
            allow_private,
            require_same_origin,
        ) {
            Ok(()) => attempt.follow(),
            Err(reason) => attempt.error(reason),
        }
    })
}

/// Prevents credential-bearing requests from following redirects across origins.
pub(crate) fn same_origin_redirect_policy(
    policy: OutboundNetworkPolicy,
    allow_private: bool,
) -> reqwest::redirect::Policy {
    redirect_policy(policy, allow_private, true)
}

pub(super) fn ssrf_redirect_policy_with_private_access(
    policy: OutboundNetworkPolicy,
    allow_private: bool,
) -> reqwest::redirect::Policy {
    redirect_policy(policy, allow_private, false)
}
