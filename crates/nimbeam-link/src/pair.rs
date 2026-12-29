use crate::{KEY_BYTES, from_hex, to_hex};

pub const SECRET_BYTES: usize = 16;

/// What the QR code of the computer holds. It is the address of the page for phones, and the
/// part after `#` stays on the phone.
#[derive(Clone, Debug, PartialEq)]
pub struct Invitation {
    pub computer: [u8; KEY_BYTES],
    pub secret: [u8; SECRET_BYTES],
    /// Host and port, the best one first.
    pub addresses: Vec<String>,
}

impl Invitation {
    pub fn link(&self) -> String {
        let (first, rest) = match self.addresses.split_first() {
            Some((first, rest)) => (first.as_str(), rest),
            None => ("", &[][..]),
        };
        let mut link = format!("http://{first}/#");
        link.push_str(&to_hex(&self.computer));
        link.push_str(&to_hex(&self.secret));
        for address in rest {
            link.push(',');
            link.push_str(address)
        }
        link
    }

    /// Reads the link of the code, also when the page has passed it on as `nimbeam://`.
    pub fn parse(link: &str) -> Option<Self> {
        let (_, rest) = link.trim().split_once("://")?;
        let (first, rest) = rest.split_once("/#")?;
        let mut parts = rest.split(',');
        let keys = from_hex(parts.next()?)?;
        let (computer, secret) = keys.split_at_checked(KEY_BYTES)?;
        let addresses = std::iter::once(first).chain(parts);
        let addresses: Vec<_> = addresses.map(String::from).collect();
        let known = |a: &String| {
            a.rsplit_once(':')
                .is_some_and(|(_, port)| port.parse::<u16>().is_ok())
        };
        addresses.iter().all(known).then_some(Self {
            computer: computer.try_into().ok()?,
            secret: secret.try_into().ok()?,
            addresses,
        })
    }

    /// The secret in the length that the handshake wants.
    pub(crate) fn mixed(secret: &[u8; SECRET_BYTES]) -> [u8; KEY_BYTES] {
        let mut key = [0; KEY_BYTES];
        key[..SECRET_BYTES].copy_from_slice(secret);
        key[SECRET_BYTES..].copy_from_slice(secret);
        key
    }
}
