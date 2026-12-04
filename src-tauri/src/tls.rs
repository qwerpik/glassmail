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

pub fn client_config() -> Result<&'static Arc<ClientConfig>, &'static rustls::Error> {
    CONFIG.as_ref()
}

pub fn connect(host: &str, mut tcp: TcpStream) -> Result<Stream, String> {
    let error = |e: &dyn std::fmt::Display| format!("Secure connection to {host} failed: {e}");
    let name = ServerName::try_from(host.to_owned()).map_err(|e| error(&e))?;
    let config = client_config().map_err(|e| error(e))?;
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
    use jni::{errors::Error, objects::JObject};

    let context = ndk_context::android_context();
    // Tao provides the process VM and keeps its global application reference alive.
    let vm = unsafe { jni::JavaVM::from_raw(context.vm().cast()) };
    vm.attach_current_thread_for_scope(|env| {
        if env.exception_check() {
            return Err(Error::JavaException);
        }
        let raw_env = env.get_raw();
        // Make a reference owned by this JNI frame before wrapping it as a JObject.
        let local = unsafe { ((**raw_env).v1_2.NewLocalRef)(raw_env, context.context().cast()) };
        if local.is_null() {
            return Err(Error::NullPtr("Android application context"));
        }
        let application = unsafe { JObject::from_raw(env, local) };
        init_android_with_env(env, application)
    })
}

#[cfg(target_os = "android")]
pub fn init_android_with_env(
    env: &mut jni::Env,
    application: jni::objects::JObject,
) -> Result<(), jni::errors::Error> {
    rustls_platform_verifier::android::init_with_env(env, application)
}

#[cfg(test)]
#[test]
#[ignore = "connects to a public TLS endpoint without credentials"]
fn public_handshake() {
    use std::{net::ToSocketAddrs, time::Duration};

    // GLASSMAIL_TLS_HOST=mail.example.org:995 checks another server.
    let target = std::env::var("GLASSMAIL_TLS_HOST").unwrap_or_else(|_| "imap.gmail.com:993".into());
    let (host, port) = target.rsplit_once(':').map(|(h, p)| (h.to_string(), p.parse::<u16>().unwrap())).unwrap();
    let host = host.as_str();
    let timeout = Duration::from_secs(10);
    let tcp = (host, port)
        .to_socket_addrs()
        .unwrap()
        .find_map(|address| TcpStream::connect_timeout(&address, timeout).ok())
        .expect("connect to public IMAP endpoint");
    tcp.set_read_timeout(Some(timeout)).unwrap();
    tcp.set_write_timeout(Some(timeout)).unwrap();
    connect(host, tcp).expect("verify the server certificate and complete TLS");
}
