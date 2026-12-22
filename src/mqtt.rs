//! Publishes the game mode state to an MQTT broker so Home Assistant can react,
//! for example by turning the TV on. Home Assistant finds the sensor by itself
//! through MQTT discovery.
//!
//! This is a small MQTT 3.1.1 client: CONNECT, PUBLISH and SUBSCRIBE with QoS 0,
//! PINGREQ and DISCONNECT are all it needs.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::settings::{Settings, DEFAULT_BASE_TOPIC, DEFAULT_DISCOVERY_PREFIX, DEFAULT_ENTITY_NAME};

const KEEP_ALIVE_SECS: u16 = 60;
const RETRY_AFTER: Duration = Duration::from_secs(10);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const SETTLE_TIME: Duration = Duration::from_secs(1);
const ONLINE: &str = "online";
const OFFLINE: &str = "offline";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub enabled: bool,
    pub tls: bool,
    /// Home Assistant may switch the mode.
    pub commands: bool,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub entity_name: String,
    pub base_topic: String,
    pub discovery_prefix: String,
}

/// The host in what the user typed, which can be a whole web address, and the
/// port if there is one. `None` when it cannot be the address of a server.
fn parse_address(text: &str) -> Option<(String, Option<u16>)> {
    let (scheme, rest) = text.trim().split_once("://").unwrap_or(("", text.trim()));
    let rest = rest.split('/').next()?;
    let (host, port) = match rest.strip_prefix('[') {
        Some(rest) => {
            let (host, after) = rest.split_once(']')?;
            (host, after.strip_prefix(':'))
        }
        None if rest.matches(':').count() == 1 => rest.split_once(':').map(|(host, port)| (host, Some(port)))?,
        None => (rest, None),
    };
    if host.is_empty() || !host.chars().all(|c| c.is_alphanumeric() || ".-_:%".contains(c)) {
        return None;
    }
    // The port of a web address belongs to the web page, not to the broker.
    let port = port.filter(|_| !scheme.to_lowercase().starts_with("http"));
    let port = port.map(|port| port.parse::<u16>().ok().filter(|port| *port > 0).ok_or(()));
    Some((host.to_string(), port.transpose().ok()?))
}

impl Config {
    pub fn from_settings(settings: &Settings) -> Self {
        let or_default = |value: &str, default: &str| {
            if value.trim().is_empty() { default.to_string() } else { value.trim().to_string() }
        };
        // What cannot be understood stays as it is, and connecting says so.
        let typed = settings.mqtt_host.trim();
        let (host, port) = parse_address(typed).unwrap_or((typed.to_string(), None));
        Self {
            enabled: settings.mqtt_enabled,
            tls: settings.mqtt_tls,
            commands: settings.mqtt_commands,
            host,
            port: port.unwrap_or(settings.mqtt_port()),
            username: settings.mqtt_username.clone(),
            password: settings.mqtt_password.clone(),
            entity_name: or_default(&settings.mqtt_entity_name, DEFAULT_ENTITY_NAME),
            base_topic: or_default(&settings.mqtt_base_topic, DEFAULT_BASE_TOPIC),
            discovery_prefix: or_default(&settings.mqtt_discovery_prefix, DEFAULT_DISCOVERY_PREFIX),
        }
    }

    pub fn address(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    /// Home Assistant ids only accept letters, digits, `_` and `-`.
    fn node_id(&self) -> String {
        self.base_topic
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect()
    }

    fn state_topic(&self) -> String {
        format!("{}/state", self.base_topic)
    }

    fn availability_topic(&self) -> String {
        format!("{}/availability", self.base_topic)
    }

    fn command_topic(&self) -> String {
        format!("{}/set", self.base_topic)
    }

    fn discovery_topic(&self) -> String {
        format!("{}/binary_sensor/{}/config", self.discovery_prefix, self.node_id())
    }

    fn switch_topic(&self) -> String {
        format!("{}/switch/{}/config", self.discovery_prefix, self.node_id())
    }

    /// An empty message removes the switch from Home Assistant.
    fn switch_payload(&self) -> String {
        if !self.commands {
            return String::new();
        }
        format!(
            concat!(
                "{{\"name\":\"Game mode\",\"unique_id\":{unique},",
                "\"state_topic\":{state},\"command_topic\":{command},\"availability_topic\":{availability},",
                "\"payload_on\":\"ON\",\"payload_off\":\"OFF\",",
                "\"device\":{{\"identifiers\":[{node}],\"name\":\"BigPictureTV\",\"model\":\"BigPictureTV\"}}}}"
            ),
            unique = json_string(&format!("{}_switch", self.node_id())),
            state = json_string(&self.state_topic()),
            command = json_string(&self.command_topic()),
            availability = json_string(&self.availability_topic()),
            node = json_string(&self.node_id()),
        )
    }

    fn discovery_payload(&self) -> String {
        let node = json_string(&self.node_id());
        format!(
            concat!(
                "{{\"name\":{name},\"unique_id\":{unique},\"object_id\":{node},",
                "\"state_topic\":{topic},\"availability_topic\":{availability},\"payload_on\":\"ON\",\"payload_off\":\"OFF\",",
                "\"device_class\":\"running\",\"device\":{{\"identifiers\":[{node}],",
                "\"name\":\"BigPictureTV\",\"model\":\"BigPictureTV\"}}}}"
            ),
            name = json_string(&self.entity_name),
            unique = json_string(&format!("{}_state", self.node_id())),
            node = node,
            topic = json_string(&self.state_topic()),
            availability = json_string(&self.availability_topic()),
        )
    }
}

pub fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn remaining_length(mut length: usize, out: &mut Vec<u8>) {
    loop {
        let mut byte = (length % 128) as u8;
        length /= 128;
        if length > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if length == 0 {
            break;
        }
    }
}

fn put_string(text: &str, out: &mut Vec<u8>) {
    let bytes = &text.as_bytes()[..text.len().min(usize::from(u16::MAX))];
    out.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
    out.extend_from_slice(bytes);
}

fn connect_packet(config: &Config) -> Vec<u8> {
    let mut body = Vec::new();
    put_string("MQTT", &mut body);
    body.push(0x04); // protocol level 3.1.1
    // The protocol allows a password only together with a user name.
    let has_password = !config.username.is_empty() && !config.password.is_empty();
    let mut flags = 0x02 | 0x04 | 0x20; // clean session, last will, retained
    if !config.username.is_empty() {
        flags |= 0x80;
    }
    if has_password {
        flags |= 0x40;
    }
    body.push(flags);
    body.extend_from_slice(&KEEP_ALIVE_SECS.to_be_bytes());
    put_string(&format!("BigPictureTV-{}", config.node_id()), &mut body);
    // The broker publishes this when the connection breaks off.
    put_string(&config.availability_topic(), &mut body);
    put_string(OFFLINE, &mut body);
    if !config.username.is_empty() {
        put_string(&config.username, &mut body);
    }
    if has_password {
        put_string(&config.password, &mut body);
    }

    packet(0x10, &body)
}

fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut packet = vec![kind];
    remaining_length(body.len(), &mut packet);
    packet.extend(body);
    packet
}

fn subscribe_packet(topic: &str) -> Vec<u8> {
    let mut body = vec![0, 1]; // packet id
    put_string(topic, &mut body);
    body.push(0); // quality of service
    packet(0x82, &body)
}

fn publish_packet(topic: &str, payload: &[u8], retain: bool) -> Vec<u8> {
    let mut body = Vec::new();
    put_string(topic, &mut body);
    body.extend_from_slice(payload);
    packet(0x30 | u8::from(retain), &body)
}

/// Takes the first complete packet out of `received`: its first byte and body.
fn take_packet(received: &mut Vec<u8>) -> Option<(u8, Vec<u8>)> {
    let mut length = 0;
    for index in 0..4 {
        let byte = *received.get(1 + index)?;
        length |= usize::from(byte & 0x7F) << (7 * index);
        if byte & 0x80 == 0 {
            let end = 2 + index + length;
            if received.len() < end {
                return None;
            }
            let packet: Vec<u8> = received.drain(..end).collect();
            return Some((packet[0], packet[2 + index..].to_vec()));
        }
    }
    // Not a valid length, so the rest cannot be understood either.
    received.clear();
    None
}

/// What a message on the command topic asks for: `true` for game mode.
fn command_in(kind: u8, body: &[u8], topic: &str) -> Option<bool> {
    // The lowest bit marks a retained message. It is an old command that the
    // broker repeats after every connect.
    if kind != 0x30 {
        return None;
    }
    let length = usize::from(u16::from_be_bytes([*body.first()?, *body.get(1)?]));
    if body.get(2..2 + length)? != topic.as_bytes() {
        return None;
    }
    match &body[2 + length..] {
        b"ON" => Some(true),
        b"OFF" => Some(false),
        _ => None,
    }
}

/// A connection to the broker. Reading gives up after the time, with an error
/// of the kind `TimedOut` or `WouldBlock`.
pub trait Connection: Send {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<()>;
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> std::io::Result<usize>;
}

impl Connection for TcpStream {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.write_all(bytes)
    }

    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> std::io::Result<usize> {
        self.set_read_timeout(Some(timeout))?;
        Read::read(self, buffer)
    }
}

pub type Connector = fn(&Config) -> Result<Box<dyn Connection>, Error>;

pub fn connect_unencrypted(config: &Config) -> Result<Box<dyn Connection>, Error> {
    let not_reachable = |error: std::io::Error| Error::not_reachable(config, error);
    let address = (config.host.as_str(), config.port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut addresses| addresses.next())
        .ok_or_else(|| Error::HostNotFound { host: config.host.clone() })?;
    let stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).map_err(not_reachable)?;
    stream.set_nodelay(true).map_err(not_reachable)?;
    stream.set_write_timeout(Some(CONNECT_TIMEOUT)).map_err(not_reachable)?;
    Ok(Box::new(stream))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidAddress { host: String },
    HostNotFound { host: String },
    NotReachable { address: String, reason: String },
    NoEncryption { address: String },
    Certificate { reason: String },
    NoAnswer,
    NotABroker,
    ProtocolVersion,
    ClientId,
    Unavailable,
    Credentials,
    NotAuthorized,
    Refused { code: u8 },
    ConnectionLost,
}

impl Error {
    pub fn not_reachable(config: &Config, reason: impl std::fmt::Display) -> Self {
        Error::NotReachable { address: config.address(), reason: reason.to_string() }
    }

    fn from_connack(code: u8) -> Self {
        match code {
            1 => Error::ProtocolVersion,
            2 => Error::ClientId,
            3 => Error::Unavailable,
            4 => Error::Credentials,
            5 => Error::NotAuthorized,
            code => Error::Refused { code },
        }
    }

    /// The interface passes [`crate::l10n::tr`], the log stays in English.
    pub fn text(&self, tr: fn(&'static str) -> &'static str) -> String {
        match self {
            Error::InvalidAddress { host } => {
                tr("Invalid server name or address: {host}").replace("{host}", host)
            }
            Error::HostNotFound { host } => tr("Server {host} not found").replace("{host}", host),
            Error::NotReachable { address, reason } => {
                // TRANSLATORS: {reason} is a message from Windows, for example "Access is denied."
                tr("Could not connect to {address}: {reason}").replace("{address}", address).replace("{reason}", reason)
            }
            Error::NoEncryption { address } => {
                tr("{address} does not accept encrypted connections. Check the TLS port on your broker.")
                    .replace("{address}", address)
            }
            Error::Certificate { reason } => {
                // TRANSLATORS: {reason} is a technical name such as "Untrusted" or "Expired".
                tr("Windows does not trust the broker certificate ({reason})").replace("{reason}", reason)
            }
            Error::NoAnswer => tr("No response from the broker").into(),
            Error::NotABroker => tr("The server is not an MQTT broker").into(),
            Error::ProtocolVersion => tr("The broker does not support this MQTT version").into(),
            Error::ClientId => tr("The broker rejected the client ID").into(),
            Error::Unavailable => tr("The broker is unavailable").into(),
            Error::Credentials => tr("Wrong user name or password").into(),
            Error::NotAuthorized => tr("This account cannot connect to the broker").into(),
            Error::Refused { code } => {
                tr("The broker refused the connection (code {code})").replace("{code}", &code.to_string())
            }
            Error::ConnectionLost => tr("Connection lost. Reconnecting…").into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Disabled,
    NoBroker,
    Connecting,
    Connected,
    Error(Error),
}

enum Command {
    Configure(Config),
    State(bool),
    Reconnect,
    Stop(Sender<()>),
}

pub struct Client {
    commands: Sender<Command>,
}

impl Client {
    /// Starts the background thread. `on_status` and `on_command` are called
    /// from that thread; a command asks for game mode or for the desktop.
    pub fn start(
        config: Config,
        connector: Connector,
        game_mode: bool,
        on_status: impl Fn(Status) + Send + 'static,
        on_command: impl Fn(bool) + Send + 'static,
    ) -> Self {
        let (commands, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("mqtt".into())
            .spawn(move || Worker::new(config, connector, game_mode, Box::new(on_status), Box::new(on_command)).run(receiver))
            .expect("mqtt thread");
        Self { commands }
    }

    pub fn configure(&self, config: Config) {
        let _ = self.commands.send(Command::Configure(config));
    }

    pub fn publish_state(&self, game_mode: bool) {
        let _ = self.commands.send(Command::State(game_mode));
    }

    pub fn reconnect(&self) {
        let _ = self.commands.send(Command::Reconnect);
    }

    /// Says goodbye to the broker, waiting a moment for that to finish.
    pub fn stop(&self) {
        let (done, finished) = mpsc::channel();
        let _ = self.commands.send(Command::Stop(done));
        let _ = finished.recv_timeout(Duration::from_secs(3));
    }
}

struct Worker {
    config: Config,
    game_mode: bool,
    connector: Connector,
    on_status: Box<dyn Fn(Status) + Send>,
    on_command: Box<dyn Fn(bool) + Send>,
    stream: Option<Box<dyn Connection>>,
    received: Vec<u8>,
    last_status: Option<Status>,
    last_ping: Instant,
    retry_at: Instant,
}

impl Worker {
    fn new(
        config: Config,
        connector: Connector,
        game_mode: bool,
        on_status: Box<dyn Fn(Status) + Send>,
        on_command: Box<dyn Fn(bool) + Send>,
    ) -> Self {
        Self {
            config,
            game_mode,
            connector,
            on_status,
            on_command,
            stream: None,
            received: Vec::new(),
            last_status: None,
            last_ping: Instant::now(),
            retry_at: Instant::now(),
        }
    }

    fn set_status(&mut self, status: Status) {
        if self.last_status.as_ref() != Some(&status) {
            if let Status::Error(error) = &status {
                crate::log::warn(&format!("MQTT: {}", error.text(|english| english)));
            }
            self.last_status = Some(status.clone());
            (self.on_status)(status);
        }
    }

    fn run(mut self, receiver: Receiver<Command>) {
        loop {
            self.maintain();
            match receiver.recv_timeout(Duration::from_secs(1)) {
                Ok(Command::Configure(config)) => {
                    if config != self.config {
                        self.disconnect();
                        self.config = config;
                        // Every typed character is a change. Wait for the last.
                        self.retry_at = Instant::now() + SETTLE_TIME;
                    }
                }
                Ok(Command::Reconnect) => {
                    self.disconnect();
                    self.last_status = None;
                    self.retry_at = Instant::now();
                }
                Ok(Command::State(game_mode)) => {
                    self.game_mode = game_mode;
                    self.publish_state();
                }
                Ok(Command::Stop(done)) => {
                    self.disconnect();
                    let _ = done.send(());
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.disconnect();
                    return;
                }
            }
        }
    }

    fn maintain(&mut self) {
        if !self.config.enabled {
            self.disconnect();
            self.set_status(Status::Disabled);
            return;
        }
        if self.config.host.is_empty() {
            self.disconnect();
            self.set_status(Status::NoBroker);
            return;
        }

        if self.stream.is_none() {
            if Instant::now() < self.retry_at {
                return;
            }
            self.set_status(Status::Connecting);
            match self.connect() {
                Ok(stream) => {
                    crate::log::info("MQTT: connected");
                    self.stream = Some(stream);
                    self.last_ping = Instant::now();
                    self.set_status(Status::Connected);
                    self.announce();
                }
                Err(error) => {
                    self.retry_at = Instant::now() + RETRY_AFTER;
                    self.set_status(Status::Error(error));
                }
            }
            return;
        }

        if self.last_ping.elapsed() >= Duration::from_secs(u64::from(KEEP_ALIVE_SECS) / 2) {
            self.last_ping = Instant::now();
            self.send(&[0xC0, 0x00]);
        }
        self.drain();
    }

    /// Repeated after every connect, so that Home Assistant is in sync.
    fn announce(&mut self) {
        let config = self.config.clone();
        if config.commands {
            self.send(&subscribe_packet(&config.command_topic()));
        }
        self.send(&publish_packet(&config.discovery_topic(), config.discovery_payload().as_bytes(), true));
        self.send(&publish_packet(&config.switch_topic(), config.switch_payload().as_bytes(), true));
        self.publish_state();
        self.send(&publish_packet(&config.availability_topic(), ONLINE.as_bytes(), true));
    }

    fn connect(&mut self) -> Result<Box<dyn Connection>, Error> {
        self.received.clear();
        if parse_address(&self.config.host).is_none() {
            return Err(Error::InvalidAddress { host: self.config.host.clone() });
        }
        let mut stream = (self.connector)(&self.config)?;
        stream.write(&connect_packet(&self.config)).map_err(|error| Error::not_reachable(&self.config, error))?;
        let started = Instant::now();
        while self.received.len() < 4 {
            let mut buffer = [0u8; 256];
            let left = CONNECT_TIMEOUT.saturating_sub(started.elapsed()).max(Duration::from_millis(1));
            match stream.read(&mut buffer, left) {
                Ok(length) if length > 0 => self.received.extend_from_slice(&buffer[..length]),
                _ => return Err(Error::NoAnswer),
            }
        }
        match self.received.drain(..4).as_slice() {
            [0x20, _, _, 0] => Ok(stream),
            [0x20, _, _, code] => Err(Error::from_connack(*code)),
            _ => Err(Error::NotABroker),
        }
    }

    fn publish_state(&mut self) {
        if self.stream.is_some() {
            let payload: &[u8] = if self.game_mode { b"ON" } else { b"OFF" };
            let topic = self.config.state_topic();
            self.send(&publish_packet(&topic, payload, true));
            crate::log::info(&format!("MQTT: published {} to {topic}", String::from_utf8_lossy(payload)));
        }
    }

    fn send(&mut self, packet: &[u8]) {
        let failed = match self.stream.as_mut() {
            Some(stream) => stream.write(packet).is_err(),
            None => false,
        };
        if failed {
            self.connection_lost();
        }
    }

    /// Reads what the broker sends, which also notices a closed connection.
    fn drain(&mut self) {
        let mut buffer = [0u8; 1024];
        let result = self.stream.as_mut().map(|stream| stream.read(&mut buffer, Duration::from_millis(10)));
        match result {
            Some(Ok(length)) if length > 0 => self.received.extend_from_slice(&buffer[..length]),
            Some(Err(error)) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Some(_) => self.connection_lost(),
            None => {}
        }
        while let Some((kind, body)) = take_packet(&mut self.received) {
            let command = command_in(kind, &body, &self.config.command_topic());
            if let Some(game_mode) = command.filter(|_| self.config.commands) {
                crate::log::info(&format!("MQTT: asked to switch game mode {}", if game_mode { "on" } else { "off" }));
                (self.on_command)(game_mode);
            }
        }
    }

    fn connection_lost(&mut self) {
        self.stream = None;
        self.retry_at = Instant::now() + RETRY_AFTER;
        self.set_status(Status::Error(Error::ConnectionLost));
    }

    fn disconnect(&mut self) {
        if let Some(mut stream) = self.stream.take() {
            // The broker only sends the last will when nobody says goodbye.
            let _ = stream.write(&publish_packet(&self.config.availability_topic(), OFFLINE.as_bytes(), true));
            let _ = stream.write(&[0xE0, 0x00]);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    fn config() -> Config {
        Config {
            enabled: true,
            tls: false,
            commands: false,
            host: "broker".into(),
            port: 1883,
            username: String::new(),
            password: String::new(),
            entity_name: "Big \"Picture\"".into(),
            base_topic: "living room/tv".into(),
            discovery_prefix: "homeassistant".into(),
        }
    }

    #[test]
    fn remaining_length_encoding() {
        let encode = |n| {
            let mut out = Vec::new();
            remaining_length(n, &mut out);
            out
        };
        assert_eq!(encode(0), [0x00]);
        assert_eq!(encode(127), [0x7F]);
        assert_eq!(encode(128), [0x80, 0x01]);
        assert_eq!(encode(16_383), [0xFF, 0x7F]);
        assert_eq!(encode(16_384), [0x80, 0x80, 0x01]);
    }

    #[test]
    fn connect_packet_without_credentials() {
        let packet = connect_packet(&config());
        let client_id = b"BigPictureTV-living_room_tv";
        assert_eq!(packet[0], 0x10);
        let will = b"\x00\x1bliving room/tv/availability\x00\x07offline";
        assert_eq!(usize::from(packet[1]), packet.len() - 2);
        assert_eq!(&packet[2..8], &[0, 4, b'M', b'Q', b'T', b'T']);
        assert_eq!(packet[8], 4);
        assert_eq!(packet[9], 0x26);
        assert_eq!(&packet[10..12], &[0, 60]);
        assert_eq!(&packet[14..14 + client_id.len()], client_id);
        assert_eq!(&packet[14 + client_id.len()..], will);
    }

    #[test]
    fn connect_packet_with_credentials() {
        let mut config = config();
        config.username = "user".into();
        config.password = "pass".into();
        let packet = connect_packet(&config);
        assert_eq!(packet[9], 0xE6);
        assert!(packet.ends_with(&[0, 4, b'u', b's', b'e', b'r', 0, 4, b'p', b'a', b's', b's']));
        config.password.clear();
        assert_eq!(connect_packet(&config)[9], 0xA6);
        let without_name = Config { password: "pass".into(), ..self::config() };
        assert_eq!(connect_packet(&without_name), connect_packet(&self::config()));
    }

    #[test]
    fn publish_packet_layout() {
        let packet = publish_packet("a/b", b"ON", true);
        assert_eq!(packet, [0x31, 7, 0, 3, b'a', b'/', b'b', b'O', b'N']);
        assert_eq!(publish_packet("a/b", b"", false)[0], 0x30);
    }

    #[test]
    fn topics_and_discovery() {
        let config = config();
        assert_eq!(config.state_topic(), "living room/tv/state");
        assert_eq!(config.discovery_topic(), "homeassistant/binary_sensor/living_room_tv/config");
        let payload = config.discovery_payload();
        assert!(payload.starts_with("{\"name\":\"Big \\\"Picture\\\"\","));
        assert!(payload.contains("\"unique_id\":\"living_room_tv_state\""));
        assert!(payload.contains("\"state_topic\":\"living room/tv/state\""));
        assert!(payload.ends_with("}}"));
        assert_eq!(payload.matches('{').count(), payload.matches('}').count());
    }

    #[test]
    fn the_switch_exists_only_with_commands() {
        assert_eq!(config().switch_payload(), "");
        let payload = Config { commands: true, ..config() }.switch_payload();
        assert!(payload.contains("\"command_topic\":\"living room/tv/set\""));
        assert!(payload.contains("\"availability_topic\":\"living room/tv/availability\""));
        assert!(payload.contains("\"unique_id\":\"living_room_tv_switch\""));
        assert_eq!(payload.matches('{').count(), payload.matches('}').count());
    }

    #[test]
    fn understands_what_is_typed_as_the_address() {
        let address = |text| parse_address(text).map(|(host, port)| (host, port.unwrap_or_default()));
        let found = |host: &str, port| Some((host.to_string(), port));
        assert_eq!(address(" 192.168.1.10 "), found("192.168.1.10", 0));
        assert_eq!(address("mqtt://broker:1884/"), found("broker", 1884));
        assert_eq!(address("https://homeassistant.local:8123/lovelace"), found("homeassistant.local", 0));
        assert_eq!(address("fe80::1%eth_0"), found("fe80::1%eth_0", 0));
        assert_eq!(address("[fe80::1]:1883"), found("fe80::1", 1883));
        assert_eq!(address("[fe80::1]"), found("fe80::1", 0));
        for text in ["", "https://", "my broker", "broker:99999", "broker:0", "broker:x", "[fe80::1", ":1883"] {
            assert_eq!(address(text), None, "{text}");
        }

        let config = |mqtt_host: &str| {
            let mqtt_host = mqtt_host.into();
            let config = Config::from_settings(&Settings { mqtt_host, mqtt_port: Some(1), ..Settings::default() });
            config.address()
        };
        assert_eq!(config("mqtt://broker"), "broker:1");
        assert_eq!(config("broker:1884"), "broker:1884");
        assert_eq!(config(" my broker "), "my broker:1");
    }

    #[test]
    fn splits_what_was_received_into_packets() {
        let long = publish_packet("t", &[b'x'; 300], false);
        let mut received = [long.as_slice(), &[0xD0, 0], &[0x30, 5, 0]].concat();
        let (kind, body) = take_packet(&mut received).unwrap();
        assert_eq!((kind, body.len()), (0x30, 303));
        assert_eq!(take_packet(&mut received), Some((0xD0, vec![])));
        assert_eq!(take_packet(&mut received), None);
        assert_eq!(received, [0x30, 5, 0], "waits for the rest");
        assert_eq!(take_packet(&mut vec![0x30]), None);

        let mut garbage = vec![0x30, 0xFF, 0xFF, 0xFF, 0xFF, 1];
        assert_eq!(take_packet(&mut garbage), None);
        assert!(garbage.is_empty());
    }

    #[test]
    fn understands_commands() {
        let command = |packet: Vec<u8>| command_in(packet[0], &packet[2..], "tv/set");
        assert_eq!(command(publish_packet("tv/set", b"ON", false)), Some(true));
        assert_eq!(command(publish_packet("tv/set", b"OFF", false)), Some(false));
        assert_eq!(command(publish_packet("tv/set", b"ON", true)), None, "an old command");
        assert_eq!(command(publish_packet("tv/set", b"on", false)), None);
        assert_eq!(command(publish_packet("tv/state", b"ON", false)), None);
        assert_eq!(command_in(0x30, &[0, 200, b't'], "tv/set"), None);
        assert_eq!(command_in(0x30, &[0], "tv/set"), None);
    }

    #[test]
    fn empty_fields_fall_back_to_defaults() {
        let settings = Settings {
            mqtt_base_topic: "  ".into(),
            mqtt_entity_name: String::new(),
            ..Settings::default()
        };
        let config = Config::from_settings(&settings);
        assert_eq!(config.base_topic, DEFAULT_BASE_TOPIC);
        assert_eq!(config.entity_name, DEFAULT_ENTITY_NAME);
    }

    #[test]
    fn ids_and_json_are_safe() {
        let config = Config { base_topic: "living-room_tv/é".into(), ..config() };
        assert_eq!(config.node_id(), "living-room_tv__");
        assert_eq!(json_string("a\"\\\n\r\t\u{1} é"), "\"a\\\"\\\\\\n\\r\\t\\u0001 é\"");
    }

    #[test]
    fn explains_errors() {
        let text = |error: Error| error.text(|english| english);
        let refusals: Vec<String> = (1..=6).map(|code| text(Error::from_connack(code))).collect();
        assert_eq!(refusals[3], "Wrong user name or password");
        assert_eq!(refusals[5], "The broker refused the connection (code 6)");
        for (index, refusal) in refusals.iter().enumerate() {
            assert!(!refusals[..index].contains(refusal));
        }
        let not_reachable = Error::NotReachable { address: "tv:1883".into(), reason: "Timed out".into() };
        assert_eq!(text(not_reachable), "Could not connect to tv:1883: Timed out");
        assert!(text(Error::Certificate { reason: "Expired".into() }).ends_with("(Expired)"));
        assert_eq!(text(Error::HostNotFound { host: "tv".into() }), "Server tv not found");
        assert_eq!(text(Error::InvalidAddress { host: "a b".into() }), "Invalid server name or address: a b");
        assert!(text(Error::NoEncryption { address: "tv:1883".into() }).starts_with("tv:1883 does not"));
        assert_eq!(Error::NoAnswer.text(|_| "translated"), "translated");
    }

    #[test]
    fn reports_why_it_cannot_connect() {
        let malformed = Config { host: "no such host".into(), ..config() };
        assert_eq!(failure(malformed), Error::InvalidAddress { host: "no such host".into() });
        let unknown = Config { host: "broker.invalid".into(), ..config() };
        assert_eq!(failure(unknown), Error::HostNotFound { host: "broker.invalid".into() });

        let config = Broker::new().config();
        let address = format!("127.0.0.1:{}", config.port);
        let error = failure(config);
        assert!(matches!(error, Error::NotReachable { address: found, .. } if found == address));

        let broker = Broker::new();
        let config = broker.config();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let (mut socket, _) = broker.0.accept().unwrap();
                read_packet(&mut socket);
            });
            let started = Instant::now();
            assert!(matches!(failure(config), Error::NoAnswer | Error::NotReachable { .. }));
            assert!(started.elapsed() < CONNECT_TIMEOUT / 2, "a closed connection is noticed at once");
        });
    }

    fn failure(config: Config) -> Error {
        worker(config).0.connect().err().unwrap()
    }

    struct Broker(TcpListener);

    impl Broker {
        fn new() -> Self {
            Self(TcpListener::bind("127.0.0.1:0").unwrap())
        }

        fn config(&self) -> Config {
            Config { host: "127.0.0.1".into(), port: self.0.local_addr().unwrap().port(), ..config() }
        }

        fn accept(&self, answer: [u8; 4]) -> TcpStream {
            let (mut socket, _) = self.0.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            assert_eq!(read_packet(&mut socket).0, 0x10);
            socket.write_all(&answer).unwrap();
            socket
        }

        /// A connected worker, after it announced itself.
        fn connected_worker(&self) -> (Worker, TcpStream, Receiver<Status>) {
            let (mut worker, statuses) = worker(self.config());
            let mut socket = std::thread::scope(|scope| {
                let socket = scope.spawn(|| self.accept(ACCEPTED));
                worker.maintain();
                socket.join().unwrap()
            });
            assert_eq!(all(&statuses), [Status::Connecting, Status::Connected]);
            assert_eq!(read_announcement(&mut socket), "living room/tv/state OFF");
            (worker, socket, statuses)
        }
    }

    const ACCEPTED: [u8; 4] = [0x20, 2, 0, 0];

    fn worker(config: Config) -> (Worker, Receiver<Status>) {
        let (sender, statuses) = mpsc::channel();
        let on_status = Box::new(move |status| sender.send(status).unwrap());
        let worker = Worker::new(config, connect_unencrypted, false, on_status, Box::new(|_| {}));
        (worker, statuses)
    }

    fn all(statuses: &Receiver<Status>) -> Vec<Status> {
        statuses.try_iter().collect()
    }

    fn read_packet(socket: &mut TcpStream) -> (u8, Vec<u8>) {
        let mut byte = [0u8; 1];
        socket.read_exact(&mut byte).unwrap();
        let kind = byte[0];
        let (mut length, mut shift) = (0, 0);
        loop {
            socket.read_exact(&mut byte).unwrap();
            length |= usize::from(byte[0] & 0x7F) << shift;
            shift += 7;
            if byte[0] & 0x80 == 0 {
                break;
            }
        }
        let mut body = vec![0u8; length];
        socket.read_exact(&mut body).unwrap();
        (kind, body)
    }

    fn read_state(socket: &mut TcpStream) -> String {
        let (kind, body) = read_packet(socket);
        assert_eq!(kind, 0x31);
        let (topic, payload) = body[2..].split_at(usize::from(body[1]));
        format!("{} {}", String::from_utf8_lossy(topic), String::from_utf8_lossy(payload))
    }

    /// Reads what follows a connect and returns the state in it.
    fn read_announcement(socket: &mut TcpStream) -> String {
        assert!(read_state(socket).contains("homeassistant/binary_sensor/"));
        assert!(read_state(socket).contains("homeassistant/switch/"));
        let state = read_state(socket);
        assert!(read_state(socket).ends_with("/availability online"));
        state
    }

    fn read_goodbye(socket: &mut TcpStream) {
        assert!(read_state(socket).ends_with("/availability offline"));
        assert_eq!(read_packet(socket), (0xE0, vec![]));
    }

    #[test]
    fn talks_to_a_broker() {
        let broker = Broker::new();
        let (sender, statuses) = mpsc::channel();
        let on_status = move |status| drop(sender.send(status));
        let client = Client::start(broker.config(), connect_unencrypted, true, on_status, |_| {});

        let mut socket = broker.accept(ACCEPTED);
        assert_eq!(read_announcement(&mut socket), "living room/tv/state ON");
        assert_eq!(statuses.recv().unwrap(), Status::Connecting);
        assert_eq!(statuses.recv().unwrap(), Status::Connected);

        client.publish_state(false);
        assert_eq!(read_state(&mut socket), "living room/tv/state OFF");

        client.configure(broker.config());
        client.publish_state(true);
        assert_eq!(read_state(&mut socket), "living room/tv/state ON", "nothing changed, so it stays connected");

        client.configure(Config { base_topic: "attic".into(), ..broker.config() });
        assert_eq!(read_state(&mut socket), "living room/tv/availability offline");
        assert_eq!(read_packet(&mut socket).0, 0xE0);
        let mut socket = broker.accept(ACCEPTED);
        assert_eq!(read_announcement(&mut socket), "attic/state ON");

        client.reconnect();
        read_goodbye(&mut socket);
        let mut socket = broker.accept(ACCEPTED);
        read_announcement(&mut socket);

        client.stop();
        read_goodbye(&mut socket);
        drop(client);

        let client = Client::start(broker.config(), connect_unencrypted, true, |_| {}, |_| {});
        let mut socket = broker.accept(ACCEPTED);
        read_announcement(&mut socket);
        drop(client);
        read_goodbye(&mut socket);
    }

    #[test]
    fn connects_once_after_several_changes() {
        let broker = Broker::new();
        let client = Client::start(broker.config(), connect_unencrypted, false, |_| {}, |_| {});
        let mut socket = broker.accept(ACCEPTED);
        read_announcement(&mut socket);
        for base_topic in ["a", "at", "att", "attic"] {
            client.configure(Config { base_topic: base_topic.into(), ..broker.config() });
        }
        read_goodbye(&mut socket);
        let mut socket = broker.accept(ACCEPTED);
        assert_eq!(read_announcement(&mut socket), "attic/state OFF");
    }

    #[test]
    fn takes_commands_from_home_assistant() {
        let broker = Broker::new();
        let (sender, commands) = mpsc::channel();
        let config = Config { commands: true, ..broker.config() };
        let on_command = move |game_mode| sender.send(game_mode).unwrap();
        let client = Client::start(config, connect_unencrypted, false, |_| {}, on_command);
        let mut socket = broker.accept(ACCEPTED);
        let (kind, body) = read_packet(&mut socket);
        assert_eq!((kind, &body[4..]), (0x82, b"living room/tv/set\0".as_slice()));
        read_announcement(&mut socket);

        let next = || commands.recv_timeout(Duration::from_secs(10)).unwrap();
        socket.write_all(&[0x90, 3, 0, 1, 0]).unwrap();
        socket.write_all(&publish_packet("living room/tv/set", b"ON", true)).unwrap();
        socket.write_all(&publish_packet("living room/tv/set", b"OFF", false)).unwrap();
        assert!(!next(), "the retained command is skipped");
        socket.write_all(&publish_packet("living room/tv/set", b"ON", false)).unwrap();
        assert!(next());
        drop(client);
    }

    #[test]
    fn ignores_commands_that_are_not_allowed() {
        let broker = Broker::new();
        let (mut worker, mut socket, _) = broker.connected_worker();
        worker.on_command = Box::new(|_| panic!("commands are off"));
        socket.write_all(&publish_packet("living room/tv/set", b"ON", false)).unwrap();
        for _ in 0..20 {
            worker.maintain();
        }
        assert!(worker.stream.is_some());
    }

    #[test]
    fn needs_to_be_enabled_and_have_an_address() {
        let (mut off, statuses) = worker(Config { enabled: false, ..config() });
        off.maintain();
        off.maintain();
        assert_eq!(all(&statuses), [Status::Disabled]);

        let (mut no_host, statuses) = worker(Config { host: String::new(), ..config() });
        no_host.maintain();
        assert_eq!(all(&statuses), [Status::NoBroker]);
    }

    #[test]
    fn waits_before_trying_again() {
        let broker = Broker::new();
        for (answer, error) in [([0x20, 2, 0, 5], Error::NotAuthorized), ([0x48, 0x54, 0x54, 0x50], Error::NotABroker)] {
            let (mut worker, statuses) = worker(broker.config());
            std::thread::scope(|scope| {
                scope.spawn(|| broker.accept(answer));
                worker.maintain();
            });
            assert_eq!(all(&statuses), [Status::Connecting, Status::Error(error)]);
            assert!(worker.retry_at > Instant::now() + RETRY_AFTER / 2);
            worker.maintain();
            assert!(all(&statuses).is_empty());
        }
    }

    #[test]
    fn keeps_the_connection_alive() {
        let broker = Broker::new();
        let (mut worker, mut socket, statuses) = broker.connected_worker();
        worker.maintain();
        worker.publish_state();
        assert_eq!(read_state(&mut socket), "living room/tv/state OFF", "too early for a ping");

        worker.last_ping = Instant::now().checked_sub(Duration::from_secs(31)).unwrap();
        worker.maintain();
        assert_eq!(read_packet(&mut socket), (0xC0, vec![]));
        assert!(worker.last_ping.elapsed() < Duration::from_secs(10));
        assert!(all(&statuses).is_empty());
    }

    struct BrokenConnection(ErrorKind);

    impl Connection for BrokenConnection {
        fn write(&mut self, _: &[u8]) -> std::io::Result<()> {
            Ok(())
        }

        fn read(&mut self, _: &mut [u8], _: Duration) -> std::io::Result<usize> {
            Err(self.0.into())
        }
    }

    #[test]
    fn only_a_timeout_keeps_the_connection() {
        for (kind, stays) in [(ErrorKind::TimedOut, true), (ErrorKind::WouldBlock, true), (ErrorKind::ConnectionReset, false)] {
            let mut worker = worker(config()).0;
            worker.on_status = Box::new(|_| {});
            worker.stream = Some(Box::new(BrokenConnection(kind)));
            worker.maintain();
            assert_eq!(worker.stream.is_some(), stays, "{kind:?}");
        }
    }

    #[test]
    fn notices_a_lost_connection() {
        let broker = Broker::new();
        let (mut worker, socket, statuses) = broker.connected_worker();
        drop(socket);
        let started = Instant::now();
        while worker.stream.is_some() && started.elapsed() < Duration::from_secs(10) {
            worker.maintain();
        }
        assert_eq!(all(&statuses), [Status::Error(Error::ConnectionLost)]);
        assert!(worker.retry_at > Instant::now() + RETRY_AFTER / 2);
    }
}
