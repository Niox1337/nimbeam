//! The proxy that agents, Git and other programs reach the network through.

use super::Environment;
use std::{
    net::Ipv4Addr,
    process::Command,
    sync::{
        Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// The value of the setting that keeps every proxy away.
pub const PROXY_OFF: &str = "off";

const NAMES: [&str; 3] = ["http_proxy", "https_proxy", "all_proxy"];
const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "::1"];
/// The networks that a host reaches by itself.
const PRIVATE: &str = "10.0.0.0/8,172.16.0.0/12,192.168.0.0/16";
const FRESH: Duration = Duration::from_secs(10);
#[cfg(any(target_os = "macos", windows))]
const READ_LIMIT: Duration = Duration::from_secs(2);

/// Proxies by the order of `NAMES`, and the hosts that are reached without one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Proxies {
    to: [Option<String>; 3],
    bypass: Vec<String>,
}

#[derive(Default)]
struct Current {
    setting: String,
    shell: Proxies,
    system: Option<(Instant, Proxies)>,
}

static CURRENT: Mutex<Current> = Mutex::new(Current {
    setting: String::new(),
    shell: Proxies {
        to: [None, None, None],
        bypass: Vec::new(),
    },
    system: None,
});

/// How often the setting or the variables of the shell have changed.
static CHANGES: AtomicU64 = AtomicU64::new(0);

fn current() -> MutexGuard<'static, Current> {
    CURRENT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Takes over the setting and the proxy variables of the login shell.
pub fn configure_proxy(setting: &str, environment: &Environment) {
    let read = |name: &str| {
        let upper = name.to_ascii_uppercase();
        environment.get(name).or_else(|| environment.get(&upper))
    };
    let shell = Proxies {
        to: NAMES.map(read),
        bypass: hosts(&read("no_proxy").unwrap_or_default(), &[',', ' ']),
    };
    let mut now = current();
    if now.setting != setting || now.shell != shell {
        now.setting = setting.into();
        now.shell = shell;
        CHANGES.fetch_add(1, Ordering::Relaxed);
    }
}

/// Differs once the setting or the variables of the shell have changed.
pub fn proxy_changes() -> u64 {
    CHANGES.load(Ordering::Relaxed)
}

/// The address of the HTTP proxy for a tunnel to a host, or `None` when it is reached directly.
pub fn proxy_for(host: &str) -> Option<String> {
    let proxies = current().proxies();
    if proxies.spares(host) {
        return None;
    }
    let [_, address, _] = proxies.for_programs().to;
    address.filter(|a| !a.is_empty())
}

/// The address in the form programs take, or `None` when it is not one of a proxy.
pub fn proxy_address(text: &str) -> Option<String> {
    let text = text.trim();
    let (scheme, rest) = text.split_once("://").unwrap_or(("http", text));
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let (host, port) = rest.rsplit_once(':')?;
    let named = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
    let numbered = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .is_some_and(|h| h.parse::<std::net::Ipv6Addr>().is_ok());
    let known = matches!(scheme, "http" | "https" | "socks5" | "socks5h");
    let port: u16 = port.parse().ok().filter(|&p| p > 0)?;
    (known && (named || numbered)).then(|| format!("{scheme}://{host}:{port}"))
}

/// The address of a relay with its scheme, or `None` when it is not one. Only `https` goes without
/// a port.
pub fn relay_address(text: &str) -> Option<String> {
    let text = text.trim().to_ascii_lowercase();
    let (scheme, host) = text.split_once("://").unwrap_or(("https", &text));
    let host = host.strip_suffix('/').unwrap_or(host);
    let (name, port) = host.split_once(':').unwrap_or(match scheme {
        "http" => (host, "80"),
        _ => (host, "443"),
    });
    let port: u16 = port.parse().ok().filter(|&p| p > 0)?;
    let named = name.contains(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b));
    match (scheme, port) {
        _ if !named => None,
        ("https", 443) => Some(format!("https://{name}")),
        ("http" | "https", _) => Some(format!("{scheme}://{name}:{port}")),
        _ => None,
    }
}

fn hosts(text: &str, ends: &[char]) -> Vec<String> {
    let hosts = text.split(ends).map(str::trim);
    hosts.filter(|h| !h.is_empty()).map(Into::into).collect()
}

/// Rewrites an exception of the system, such as `*.example.com` or `192.168.*`, for `no_proxy`.
#[cfg(any(target_os = "macos", windows, test))]
fn exception(entry: &str) -> Option<String> {
    let (prefix, bits) = match entry.split_once('/') {
        Some((prefix, bits)) => (prefix, bits.parse::<u8>().ok()),
        None => (entry.strip_suffix(".*").unwrap_or_default(), None),
    };
    let octets: Option<Vec<u8>> = prefix.split('.').map(|o| o.parse().ok()).collect();
    if let Some(mut octets) = octets.filter(|o| o.len() <= 4) {
        let bits = bits.unwrap_or(8 * octets.len() as u8);
        octets.resize(4, 0);
        let [a, b, c, d] = octets[..] else {
            return None;
        };
        return Some(format!("{a}.{b}.{c}.{d}/{bits}"));
    }
    let host = entry.trim_start_matches('*');
    (!host.is_empty() && !host.contains(['*', '/', '<'])).then(|| host.into())
}

#[cfg(any(target_os = "macos", windows, test))]
fn bare(address: &str) -> &str {
    let address = address.split_once("://").map_or(address, |(_, a)| a);
    address.trim_end_matches('/')
}

impl Proxies {
    fn is_empty(&self) -> bool {
        self.to.iter().all(Option::is_none)
    }

    /// Whether an exception names the host, a domain above it or a network with its address.
    fn spares(&self, host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        let ip = host.parse::<Ipv4Addr>().ok();
        let mut entries = self.bypass.iter().map(String::as_str).chain(LOOPBACK);
        entries.any(|entry| {
            let Some(ip) = ip else {
                let name = entry.trim_start_matches('.').to_ascii_lowercase();
                let rest = host.strip_suffix(&name);
                return entry == "*" || rest.is_some_and(|r| r.is_empty() || r.ends_with('.'));
            };
            let (net, bits) = entry.split_once('/').unwrap_or((entry, "32"));
            let (Ok(net), Ok(bits @ 0..=32)) = (net.parse::<Ipv4Addr>(), bits.parse::<u32>())
            else {
                return entry == "*";
            };
            let differs = u32::from(ip) ^ u32::from(net);
            differs.checked_shr(32 - bits).unwrap_or_default() == 0
        })
    }

    /// Not every program supports SOCKS, so those proxies are reached through the bridge. Many
    /// programs do not read the last address, so it also stands in for the others.
    fn for_programs(mut self) -> Self {
        static BRIDGE: OnceLock<Option<String>> = OnceLock::new();
        let all = self.to[2].clone();
        for address in &mut self.to {
            *address = address.take().or_else(|| all.clone());
            if let Some(address) = address.as_mut().filter(|a| a.starts_with("socks"))
                && let Some(bridge) = BRIDGE.get_or_init(|| super::bridge::start().ok())
            {
                address.clone_from(bridge)
            }
        }
        self
    }

    /// The addresses of the system have no scheme. SOCKS only counts without another proxy.
    #[cfg(any(target_os = "macos", windows, test))]
    fn from_system(http: Option<&str>, https: Option<&str>, socks: Option<&str>) -> Self {
        let address = |a: &str| format!("http://{}", bare(a));
        let to = [http.map(address), https.map(address), None];
        let mut proxies = Self { to, bypass: vec![] };
        if proxies.is_empty() {
            proxies.to[2] = socks.map(|a| format!("socks5h://{}", bare(a)))
        }
        proxies
    }

    /// Reads the output of `scutil --proxy`.
    #[cfg(any(target_os = "macos", test))]
    fn from_scutil(text: &str) -> Self {
        let pairs: Vec<_> = text
            .lines()
            .filter_map(|l| l.trim().split_once(" : "))
            .collect();
        let value = |name: String| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| *v);
        let read = |name: &str| {
            value(format!("{name}Enable")).filter(|&v| v == "1")?;
            let host = value(format!("{name}Proxy"))?;
            Some(format!("{}:{}", bare(host), value(format!("{name}Port"))?))
        };
        let [http, https, socks] = ["HTTP", "HTTPS", "SOCKS"].map(read);
        let mut proxies = Self::from_system(http.as_deref(), https.as_deref(), socks.as_deref());
        proxies.bypass = pairs
            .iter()
            .filter(|(k, _)| k.parse::<u32>().is_ok())
            .filter_map(|(_, v)| exception(v))
            .collect();
        proxies
    }

    /// Reads the output of `reg query` for the Internet Settings of Windows.
    #[cfg(any(windows, test))]
    fn from_registry(text: &str) -> Self {
        let value = |name: &str| {
            text.lines().find_map(|line| {
                let mut words = line.split_whitespace();
                (words.next()? == name).then(|| words.nth(1))?
            })
        };
        let server = value("ProxyServer").filter(|_| value("ProxyEnable") == Some("0x1"));
        let Some(server) = server else {
            return Self::default();
        };
        let part = |name: &str| {
            let mut parts = server.split(';').filter_map(|p| p.split_once('='));
            parts.find(|(k, _)| *k == name).map(|(_, v)| v)
        };
        let mut proxies = if server.contains('=') {
            Self::from_system(part("http"), part("https"), part("socks"))
        } else if server.starts_with("socks") {
            Self::from_system(None, None, Some(server))
        } else {
            Self::from_system(Some(server), Some(server), None)
        };
        let bypass = hosts(value("ProxyOverride").unwrap_or_default(), &[';']);
        proxies.bypass = bypass.iter().filter_map(|h| exception(h)).collect();
        proxies
    }

    #[cfg(target_os = "macos")]
    fn system() -> Option<Self> {
        read_system(Command::new("/usr/sbin/scutil").arg("--proxy")).map(|t| Self::from_scutil(&t))
    }

    #[cfg(windows)]
    fn system() -> Option<Self> {
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";
        read_system(Command::new("reg.exe").args(["query", key])).map(|t| Self::from_registry(&t))
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    fn system() -> Option<Self> {
        None
    }

    /// The variables for a program, in both spellings. `None` takes one away.
    fn variables(&self) -> Vec<(String, Option<String>)> {
        let mut out = Vec::new();
        let mut add = |name: &str, value: Option<String>| {
            out.push((name.to_owned(), value.clone()));
            if cfg!(not(windows)) {
                out.push((name.to_ascii_uppercase(), value))
            }
        };
        for (name, address) in NAMES.iter().zip(&self.to) {
            add(name, address.clone())
        }
        if !self.is_empty() {
            let mut bypass = self.bypass.clone();
            for host in LOOPBACK {
                if !bypass.iter().any(|h| h == host || h == "*") {
                    bypass.push(host.into())
                }
            }
            add("no_proxy", Some(bypass.join(",")));
            // Node reads the variables above only when it is told to.
            out.push(("NODE_USE_ENV_PROXY".into(), Some("1".into())));
            // Git stores the password of a proxy that works, and the one of a bridge does not last.
            let mut addresses = self.to.iter().flatten();
            if let Some(place) = addresses.find_map(|a| super::bridge::bridge_place(a)) {
                let helper = format!("'credential.http://{place}.helper='");
                out.push(("GIT_CONFIG_PARAMETERS".into(), Some(helper)))
            }
        }
        out
    }
}

#[cfg(any(target_os = "macos", windows))]
fn read_system(cmd: &mut Command) -> Option<String> {
    let out = nimbeam_git::process::run_limited(cmd, READ_LIMIT, 1 << 16).ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

impl Current {
    fn proxies(&mut self) -> Proxies {
        if self.setting == PROXY_OFF {
            return Proxies::default();
        }
        if let Some(address) = proxy_address(&self.setting) {
            return Proxies {
                to: NAMES.map(|_| Some(address.clone())),
                bypass: self.shell.bypass.clone(),
            };
        }
        if !self.shell.is_empty() {
            return self.shell.clone();
        }
        if self
            .system
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() >= FRESH)
        {
            self.system = Some((Instant::now(), Proxies::system().unwrap_or_default()))
        }
        self.system
            .as_ref()
            .map(|s| s.1.clone())
            .unwrap_or_default()
    }
}

/// The variables for a program that uses the chosen proxy. `None` takes one away.
pub fn proxy_variables() -> Vec<(String, Option<String>)> {
    current().proxies().for_programs().variables()
}

/// The variables that a login shell does not set by itself.
pub(super) fn added_variables() -> Vec<(String, Option<String>)> {
    let mut now = current();
    let proxies = now.proxies().for_programs();
    if now.setting.is_empty() && proxies == now.shell {
        return vec![];
    }
    proxies.variables()
}

/// Lets a program reach the network through the chosen proxy.
pub fn use_proxy(cmd: &mut Command) {
    for (name, value) in proxy_variables() {
        match value {
            Some(value) => cmd.env(name, value),
            None => cmd.env_remove(name),
        };
    }
}

/// The proxy for a connection of the bridge.
pub(super) fn upstream(tunnel: bool) -> Option<String> {
    let [http, https, all] = current().proxies().to;
    if tunnel { https } else { http }.or(all)
}

/// Whether a computer with these variables reaches the network through a proxy of its own.
pub(crate) fn has_proxy(variables: &[(String, String)]) -> bool {
    let named = |name: &str| NAMES.iter().any(|n| n.eq_ignore_ascii_case(name));
    variables
        .iter()
        .any(|(name, value)| named(name) && !value.is_empty())
        || !current().proxies().is_empty()
}

/// Whether this computer has a proxy, as far as is known without asking the system.
pub(crate) fn knows_proxy() -> bool {
    let now = current();
    match &*now.setting {
        PROXY_OFF => false,
        "" => {
            let system = now.system.as_ref();
            !now.shell.is_empty() || system.is_some_and(|(_, proxies)| !proxies.is_empty())
        }
        _ => true,
    }
}

/// The variables that lead programs on a host to the proxy of this computer, or none without one.
/// `bridge` is its address there, and `direct` names what the host reaches by itself.
pub(crate) fn carried_proxy(bridge: &str, direct: Option<&str>) -> Vec<(String, String)> {
    let [http, https, all] = current().proxies().to;
    let to = [http.or(all.clone()), https.or(all.clone()), all];
    let mut out = Vec::new();
    for (name, address) in NAMES.iter().zip(to) {
        // A host reaches a proxy with an encrypted connection by itself.
        let own = address.map(|a| match a.starts_with("https://") {
            true => a,
            false => bridge.into(),
        });
        out.extend(own.map(|address| ((*name).to_owned(), address)))
    }
    if !out.is_empty() {
        let direct = direct.map(|hosts| format!(",{hosts}")).unwrap_or_default();
        out.push(("no_proxy".into(), format!("{PRIVATE}{direct}")))
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_need_a_host_and_a_port_and_never_a_password() {
        for (text, used) in [
            ("127.0.0.1:7890", "http://127.0.0.1:7890"),
            (" http://proxy.example:8080/ ", "http://proxy.example:8080"),
            ("socks5h://[::1]:1080", "socks5h://[::1]:1080"),
        ] {
            assert_eq!(proxy_address(text).as_deref(), Some(used));
        }
        for text in [
            "",
            "proxy.example",
            "http://:80",
            "ftp://a:1",
            "a:0",
            "a:80/path",
            "http://me:secret@proxy.example:80",
            "a b:80",
        ] {
            assert_eq!(proxy_address(text), None, "{text}");
        }
    }

    #[test]
    fn a_relay_has_a_scheme_and_a_name() {
        for (text, used) in [
            ("Relay.Example.com/", "https://relay.example.com"),
            (
                "https://relay.example.com:8443",
                "https://relay.example.com:8443",
            ),
            ("HTTPS://relay.example.com:443", "https://relay.example.com"),
            ("http://10.0.0.2", "http://10.0.0.2:80"),
        ] {
            assert_eq!(relay_address(text).as_deref(), Some(used));
        }
        for text in ["", "ftp://a", "a/path", "me@a", "a:0", "https://"] {
            assert_eq!(relay_address(text), None, "{text}");
        }
    }

    #[test]
    fn the_setting_goes_before_the_shell_and_loopback_stays_direct() {
        let at = |setting: &str| Current {
            setting: setting.into(),
            shell: Proxies {
                to: [None, Some("http://shell:1".into()), None],
                bypass: vec!["corp".into()],
            },
            system: None,
        };
        let find = |setting: &str, name: &str| {
            let vars = at(setting).proxies().variables();
            vars.into_iter().find(|(k, _)| k == name).map(|(_, v)| v)
        };
        assert_eq!(find("", "https_proxy"), Some(Some("http://shell:1".into())));
        assert_eq!(find("", "http_proxy"), Some(None));
        let direct = "corp,localhost,127.0.0.1,::1";
        assert_eq!(find("", "no_proxy"), Some(Some(direct.into())));
        let own = Some(Some("http://own:2".into()));
        assert_eq!(find("own:2", "https_proxy"), own);
        assert_eq!(find(PROXY_OFF, "https_proxy"), Some(None));
        assert_eq!(find(PROXY_OFF, "no_proxy"), None);
        let git = "GIT_CONFIG_PARAMETERS";
        assert_eq!(find("own:2", git), None);
        let helper = Some(Some("'credential.http://127.0.0.1:3.helper='".into()));
        let bridge = Proxies {
            to: [Some("http://nimbeam:key@127.0.0.1:3".into()), None, None],
            bypass: vec![],
        };
        let mut vars = bridge.variables().into_iter();
        assert_eq!(vars.find(|(k, _)| k == git).map(|(_, v)| v), helper);
        let spared = Proxies {
            bypass: [".corp", "10.0.0.0/8"].map(Into::into).into(),
            ..Proxies::default()
        };
        for (host, direct) in [
            ("a.corp", true),
            ("acorp", false),
            ("10.1.2.3", true),
            ("11.1.2.3", false),
            ("127.0.0.1", true),
        ] {
            assert_eq!(spared.spares(host), direct, "{host}");
        }
    }

    #[test]
    fn system_settings_become_variables() {
        let mac = Proxies::from_scutil(
            "<dictionary> {\n  ExceptionsList : <array> {\n    0 : *.local\n    1 : 169.254/16\n    2 : 10.*\n    3 : 172.2*\n  }\n  HTTPSEnable : 1\n  HTTPSPort : 7890\n  HTTPSProxy : 127.0.0.1\n  HTTPEnable : 0\n  HTTPPort : 1\n  HTTPProxy : old\n  SOCKSEnable : 1\n  SOCKSPort : 7891\n  SOCKSProxy : 127.0.0.1\n}",
        );
        assert_eq!(mac.to, [None, Some("http://127.0.0.1:7890".into()), None]);
        assert_eq!(mac.bypass, [".local", "169.254.0.0/16", "10.0.0.0/8"]);
        let windows = |server: &str| {
            Proxies::from_registry(&format!(
                "    ProxyEnable    REG_DWORD    0x1\r\n    ProxyServer    REG_SZ    {server}\r\n    ProxyOverride    REG_SZ    192.168.*;<local>\r\n"
            ))
        };
        let both = windows("127.0.0.1:7890");
        assert_eq!(both.to[0], both.to[1]);
        assert_eq!(both.bypass, ["192.168.0.0/16"]);
        let socks = windows("socks=127.0.0.1:7891");
        let address = Some("socks5h://127.0.0.1:7891".into());
        assert_eq!(socks.to, [None, None, address]);
    }
}
