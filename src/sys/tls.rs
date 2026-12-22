//! An encrypted connection to the MQTT broker. Windows does the encryption and
//! checks the certificate against the ones it trusts.

use std::io::{Error as IoError, ErrorKind, Result as IoResult};
use std::time::{Duration, Instant};

use windows::core::{Result, HSTRING};
use windows::Networking::HostName;
use windows::Networking::Sockets::{SocketProtectionLevel, SocketSslErrorSeverity, StreamSocket};
use windows::Security::Cryptography::Certificates::ChainValidationResult;
use windows::Storage::Streams::{DataReader, DataReaderLoadOperation, DataWriter, InputStreamOptions};
use windows_future::AsyncStatus;

use super::audio;
use crate::mqtt::{connect_unencrypted, Config, Connection, Error, CONNECT_TIMEOUT};

struct TlsConnection {
    socket: StreamSocket,
    reader: DataReader,
    writer: DataWriter,
    loading: Option<DataReaderLoadOperation>,
}

impl Drop for TlsConnection {
    /// A pending read would keep the connection open.
    fn drop(&mut self) {
        let _ = self.socket.Close();
    }
}

/// Waits until the operation has ended. False when the time is up.
fn ended(status: impl Fn() -> Result<AsyncStatus>, timeout: Duration) -> Result<bool> {
    let started = Instant::now();
    while status()? == AsyncStatus::Started {
        if started.elapsed() >= timeout {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(true)
}

fn certificate_problem(problem: ChainValidationResult) -> String {
    match problem {
        ChainValidationResult::Untrusted => "Untrusted".into(),
        ChainValidationResult::Revoked => "Revoked".into(),
        ChainValidationResult::Expired => "Expired".into(),
        ChainValidationResult::IncompleteChain => "IncompleteChain".into(),
        ChainValidationResult::InvalidSignature => "InvalidSignature".into(),
        ChainValidationResult::WrongUsage => "WrongUsage".into(),
        ChainValidationResult::InvalidName => "InvalidName".into(),
        other => format!("error {}", other.0),
    }
}

fn certificate_error(socket: &StreamSocket) -> Option<Error> {
    let information = socket.Information().ok()?;
    if information.ServerCertificateErrorSeverity().ok()? == SocketSslErrorSeverity::None {
        return None;
    }
    let problems: Vec<String> = information.ServerCertificateErrors().ok()?.into_iter().map(certificate_problem).collect();
    Some(Error::Certificate { reason: problems.join(", ") })
}

pub fn connect(config: &Config) -> std::result::Result<Box<dyn Connection>, Error> {
    let not_reachable = |error: windows::core::Error| Error::not_reachable(config, error.message());
    audio::init_thread();
    let socket = StreamSocket::new().map_err(not_reachable)?;
    // A certificate authority at home has no list of revoked certificates.
    socket
        .Control()
        .and_then(|control| control.IgnorableServerCertificateErrors())
        .and_then(|errors| errors.Append(ChainValidationResult::RevocationInformationMissing))
        .map_err(not_reachable)?;
    let host = HostName::CreateHostName(&HSTRING::from(&config.host))
        .map_err(|_| Error::HostNotFound { host: config.host.clone() })?;
    let port = HSTRING::from(config.port.to_string());
    let connecting = socket
        .ConnectWithProtectionLevelAsync(&host, &port, SocketProtectionLevel::Tls12)
        .map_err(not_reachable)?;
    if !ended(|| connecting.Status(), CONNECT_TIMEOUT).map_err(not_reachable)? {
        let _ = connecting.Cancel();
        return Err(Error::NoAnswer);
    }
    connecting.GetResults().map_err(|error| {
        certificate_error(&socket).unwrap_or_else(|| match connect_unencrypted(config) {
            Ok(_) => Error::NoEncryption { address: config.address() },
            Err(Error::NotReachable { .. }) => not_reachable(error),
            Err(other) => other,
        })
    })?;

    let connection = || -> Result<TlsConnection> {
        let reader = DataReader::CreateDataReader(&socket.InputStream()?)?;
        reader.SetInputStreamOptions(InputStreamOptions::Partial)?;
        let writer = DataWriter::CreateDataWriter(&socket.OutputStream()?)?;
        Ok(TlsConnection { socket: socket.clone(), reader, writer, loading: None })
    };
    Ok(Box::new(connection().map_err(not_reachable)?))
}

fn io_error(error: windows::core::Error) -> IoError {
    IoError::other(error.message())
}

impl Connection for TlsConnection {
    fn write(&mut self, bytes: &[u8]) -> IoResult<()> {
        self.writer.WriteBytes(bytes).map_err(io_error)?;
        let storing = self.writer.StoreAsync().map_err(io_error)?;
        if !ended(|| storing.Status(), CONNECT_TIMEOUT).map_err(io_error)? {
            let _ = storing.Cancel();
            return Err(ErrorKind::TimedOut.into());
        }
        storing.GetResults().map(|_| ()).map_err(io_error)
    }

    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> IoResult<usize> {
        // Data can arrive after the time is up, so the operation is kept and
        // the next call continues with it.
        let loading = match self.loading.take() {
            Some(loading) => loading,
            None => self.reader.LoadAsync(buffer.len() as u32).map_err(io_error)?,
        };
        if !ended(|| loading.Status(), timeout).map_err(io_error)? {
            self.loading = Some(loading);
            return Err(ErrorKind::TimedOut.into());
        }
        let length = loading.GetResults().map_err(io_error)? as usize;
        let length = length.min(buffer.len());
        self.reader.ReadBytes(&mut buffer[..length]).map_err(io_error)?;
        Ok(length)
    }
}
