//! TLS for all three mail protocols, using the platform's trust store.

use std::{
    net::TcpStream,
    sync::{Arc, LazyLock},
};

use lettre::transport::smtp::client::TlsParameters;
use rustls::{ClientConfig, ClientConnection, StreamOwned, pki_types::ServerName};
use rustls_platform_verifier::BuilderVerifierExt;

pub type Stream = StreamOwned<ClientConnection, TcpStream>;

static CONFIG: LazyLock<Result<Arc<ClientConfig>, rustls::Error>> = LazyLock::new(|| {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_platform_verifier()?
        .with_no_client_auth();
    Ok(Arc::new(config))
});

pub fn connect(host: &str, mut tcp: TcpStream) -> Result<Stream, String> {
    let error = |e: &dyn std::fmt::Display| format!("Secure connection to {host} failed: {e}");
    let name = ServerName::try_from(host.to_owned()).map_err(|e| error(&e))?;
    let config = CONFIG.as_ref().map_err(|e| error(e))?;
    let mut tls = ClientConnection::new(Arc::clone(config), name).map_err(|e| error(&e))?;
    while tls.is_handshaking() {
        tls.complete_io(&mut tcp).map_err(|e| error(&e))?;
    }
    Ok(StreamOwned::new(tls, tcp))
}

pub fn smtp_parameters(host: &str) -> Result<TlsParameters, lettre::transport::smtp::Error> {
    let builder = TlsParameters::builder(host.to_owned());
    // lettre's platform-verifier integration requires an extra-root API the
    // Android verifier does not expose. Import Android's trust roots instead.
    #[cfg(target_os = "android")]
    let builder = {
        use lettre::transport::smtp::client::{Certificate, CertificateStore};

        static ROOTS: LazyLock<Vec<Certificate>> = LazyLock::new(crate::android::trust_roots);
        if ROOTS.is_empty() {
            builder.certificate_store(CertificateStore::WebpkiRoots)
        } else {
            ROOTS.iter().cloned().fold(
                builder.certificate_store(CertificateStore::None),
                |builder, cert| builder.add_root_certificate(cert),
            )
        }
    };
    builder.build_rustls()
}

#[cfg(target_os = "android")]
pub fn init_android() -> Result<(), jni::errors::Error> {
    let context = ndk_context::android_context();
    // Tao keeps the application context's global reference alive for the process.
    let vm = unsafe { jni::JavaVM::from_raw(context.vm().cast()) };
    vm.attach_current_thread_for_scope(|env| {
        let application = unsafe { jni::objects::JObject::from_raw(env, context.context().cast()) };
        rustls_platform_verifier::android::init_with_env(env, application)
    })
}

#[cfg(test)]
#[test]
#[ignore = "connects to a public TLS endpoint without credentials"]
fn public_handshake() {
    use std::{net::ToSocketAddrs, time::Duration};

    let host = "imap.gmail.com";
    let timeout = Duration::from_secs(10);
    let tcp = (host, 993)
        .to_socket_addrs()
        .unwrap()
        .find_map(|address| TcpStream::connect_timeout(&address, timeout).ok())
        .expect("connect to public IMAP endpoint");
    tcp.set_read_timeout(Some(timeout)).unwrap();
    tcp.set_write_timeout(Some(timeout)).unwrap();
    connect(host, tcp).expect("verify the server certificate and complete TLS");
}
