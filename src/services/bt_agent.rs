//! A BlueZ pairing agent, so devices that confirm a passkey or ask for a PIN can
//! be paired from the Bluetooth card (amane's own `pair` only handles devices
//! that need no confirmation).
//!
//! BlueZ calls the agent and waits for an answer; each call parks on a channel
//! until the user answers in the card, or gives up after a minute.

use std::sync::Mutex;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

use amane::{Bus, Service};
use zbus::zvariant::{ObjectPath, OwnedObjectPath};

use crate::services::hypr::Hypr;
use crate::services::ui_state::{Open, Panel, Ui};

const AGENT_PATH: &str = "/org/hyprland_shell/agent";

#[derive(Debug, Clone, PartialEq)]
pub enum RequestKind {
    /// Both screens show this number; the user confirms they match.
    Confirm(u32),
    /// The device wants to connect or pair without a code.
    Authorize,
    /// The device wants to use a service, like audio.
    AuthorizeService(String),
    /// Type a PIN (legacy devices).
    PinCode,
    /// Type a numeric passkey.
    Passkey,
    /// Type this PIN on the device.
    ShowPin(String),
    /// Type this passkey on the device.
    ShowPasskey(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentRequest {
    pub device: String,
    pub kind: RequestKind,
}

#[derive(Debug)]
pub enum Reply {
    Accept,
    Reject,
    Text(String),
}

#[derive(Default)]
pub struct BtAgent {
    pub request: Option<AgentRequest>,
    pub registered: bool,
}

static WAITING: Mutex<Option<Sender<Reply>>> = Mutex::new(None);

impl BtAgent {
    /// Answers the request shown in the card.
    pub fn answer(reply: Reply) {
        if let Ok(mut waiting) = WAITING.lock()
            && let Some(sender) = waiting.take() {
                let _ = sender.send(reply);
            }
        BtAgent::write().request = None;
    }

    fn ask(device: &OwnedObjectPath, kind: RequestKind) -> Reply {
        let name = device_name(device.as_str());
        let (sender, receiver) = mpsc::channel();

        if let Ok(mut waiting) = WAITING.lock() {
            *waiting = Some(sender);
        }

        BtAgent::write().request = Some(AgentRequest { device: name, kind: kind.clone() });

        // show the card on the monitor the user is looking at
        let monitor = Hypr::read().focused_monitor.clone();
        Ui::write().open = Some(Open { panel: Panel::Bluetooth, monitor });

        // a code to display needs no answer, the device itself confirms
        let shown_only = matches!(kind, RequestKind::ShowPin(_) | RequestKind::ShowPasskey(_));
        if shown_only {
            return Reply::Accept;
        }

        let reply = receiver.recv_timeout(Duration::from_secs(60)).unwrap_or(Reply::Reject);
        BtAgent::write().request = None;
        reply
    }

    fn clear() {
        if let Ok(mut waiting) = WAITING.lock() {
            waiting.take();
        }
        if BtAgent::read().request.is_some() {
            BtAgent::write().request = None;
        }
    }
}

fn device_name(path: &str) -> String {
    let alias = Bus::system().property("org.bluez", path, "org.bluez.Device1", "Alias");
    let alias = alias.text();
    if alias.is_empty() { path.rsplit('/').next().unwrap_or(path).replace("dev_", "").replace('_', ":") } else { alias.to_string() }
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum AgentError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
    Canceled(String),
}

struct Agent;

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {
        BtAgent::clear();
    }

    fn request_pin_code(&self, device: OwnedObjectPath) -> Result<String, AgentError> {
        match BtAgent::ask(&device, RequestKind::PinCode) {
            Reply::Text(pin) => Ok(pin),
            _ => Err(AgentError::Rejected(String::from("rejected"))),
        }
    }

    fn display_pin_code(&self, device: OwnedObjectPath, pincode: String) {
        BtAgent::ask(&device, RequestKind::ShowPin(pincode));
    }

    fn request_passkey(&self, device: OwnedObjectPath) -> Result<u32, AgentError> {
        match BtAgent::ask(&device, RequestKind::Passkey) {
            Reply::Text(text) => text.trim().parse().map_err(|_| AgentError::Rejected(String::from("not a number"))),
            _ => Err(AgentError::Rejected(String::from("rejected"))),
        }
    }

    fn display_passkey(&self, device: OwnedObjectPath, passkey: u32, _entered: u16) {
        BtAgent::ask(&device, RequestKind::ShowPasskey(passkey));
    }

    fn request_confirmation(&self, device: OwnedObjectPath, passkey: u32) -> Result<(), AgentError> {
        match BtAgent::ask(&device, RequestKind::Confirm(passkey)) {
            Reply::Accept => Ok(()),
            _ => Err(AgentError::Rejected(String::from("rejected"))),
        }
    }

    fn request_authorization(&self, device: OwnedObjectPath) -> Result<(), AgentError> {
        match BtAgent::ask(&device, RequestKind::Authorize) {
            Reply::Accept => Ok(()),
            _ => Err(AgentError::Rejected(String::from("rejected"))),
        }
    }

    fn authorize_service(&self, device: OwnedObjectPath, uuid: String) -> Result<(), AgentError> {
        // devices that are already paired get their services without asking again
        let paired = Bus::system().property("org.bluez", device.as_str(), "org.bluez.Device1", "Paired").bool();
        if paired {
            return Ok(());
        }
        match BtAgent::ask(&device, RequestKind::AuthorizeService(uuid)) {
            Reply::Accept => Ok(()),
            _ => Err(AgentError::Canceled(String::from("canceled"))),
        }
    }

    fn cancel(&self) {
        BtAgent::clear();
    }
}

fn register(connection: &zbus::blocking::Connection) -> bool {
    let Ok(path) = ObjectPath::try_from(AGENT_PATH) else {
        return false;
    };
    let registered = connection.call_method(
        Some("org.bluez"),
        "/org/bluez",
        Some("org.bluez.AgentManager1"),
        "RegisterAgent",
        &(&path, "DisplayYesNo"),
    );
    let already = matches!(&registered, Err(zbus::Error::MethodError(name, _, _)) if name.as_str() == "org.bluez.Error.AlreadyExists");
    if registered.is_err() && !already {
        return false;
    }
    let _ = connection.call_method(
        Some("org.bluez"),
        "/org/bluez",
        Some("org.bluez.AgentManager1"),
        "RequestDefaultAgent",
        &(&path,),
    );
    true
}

impl Service for BtAgent {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let connection = zbus::blocking::connection::Builder::system()
            .and_then(|builder| builder.serve_at(AGENT_PATH, Agent))
            .and_then(|builder| builder.build());

        let Ok(connection) = connection else {
            return;
        };

        // bluetoothd forgets agents when it restarts, so the registration is renewed
        loop {
            let registered = register(&connection);
            if BtAgent::read().registered != registered {
                BtAgent::write().registered = registered;
            }
            thread::sleep(Duration::from_secs(30));
        }
    }
}
