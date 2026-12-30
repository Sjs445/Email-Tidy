use std::{io, net::{IpAddr, SocketAddr, ToSocketAddrs}};

fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !(v4.is_private() || v4.is_loopback() || v4.is_link_local()
            || v4.is_unspecified() || v4.is_broadcast()),
        // global unicast only (2000::/3)
        IpAddr::V6(v6) => v6.segments()[0] & 0xe000 == 0x2000,
    }
}

fn resolve(netloc: &str) -> io::Result<Vec<SocketAddr>> {
    Ok(netloc.to_socket_addrs()?.filter(|a| is_public(a.ip())).collect())
}

pub fn one_click(url: &str) -> Result<u16, Box<ureq::Error>> {
    let agent = ureq::AgentBuilder::new()
        .https_only(true)
        .redirects(0)
        .resolver(resolve)
        .timeout(std::time::Duration::from_secs(10))
        .build();
    let response = agent.post(url).send_form(&[("List-Unsubscribe", "One-Click")])?;
    Ok(response.status())
}

/// A short explanation to show the user
pub fn describe(error: &ureq::Error) -> &'static str {
    match error {
        ureq::Error::Status(..) => "Sender rejected the request.",
        ureq::Error::Transport(_) => "Sender didn't respond. This may be spam.",
    }
}
