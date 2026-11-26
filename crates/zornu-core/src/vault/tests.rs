use super::*;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};

struct TestEntry(keyring::Entry);
impl Drop for TestEntry {
    fn drop(&mut self) {
        match self.0.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(err) if std::thread::panicking() => eprintln!("临时 OS 密钥条目清理失败：{err}"),
            Err(err) => panic!("无法清理临时 OS 密钥条目：{err}"),
        }
    }
}

fn definition(target: Option<String>) -> CredentialDefinition {
    CredentialDefinition {
        provider: "temporary-service".into(),
        display_name: "Local fixture".into(),
        fields: vec!["KEY".into()],
        handshake: target.map(|url| CredentialHandshake {
            url,
            header: "Authorization".into(),
            field: "KEY".into(),
        }),
    }
}
fn fields(value: &str) -> SecretFields {
    BTreeMap::from([("KEY".into(), Zeroizing::new(value.to_owned()))])
}

async fn read_headers(stream: &mut TcpStream) -> String {
    let mut reader = BufReader::new(stream);
    let mut headers = String::new();
    loop {
        let n = reader.read_line(&mut headers).await.unwrap();
        if n == 0 || headers.ends_with("\r\n\r\n") {
            return headers;
        }
    }
}

#[tokio::test]
async fn operating_system_keyring_handshake_isolated_and_single_use() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = Vault::new(tmp.path());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let def = definition(Some(format!(
        "http://{}/verify",
        listener.local_addr().unwrap()
    )));
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).unwrap();
    let secret = format!("test-{}", blake3::hash(&random));
    vault.define(&def).unwrap();
    // The service includes this unique temp home's digest. Install cleanup before any OS write.
    let guard = TestEntry(entry(tmp.path(), &def.provider).unwrap());
    let expected = secret.clone();
    let handshake = tokio::spawn(async move {
        let (mut conn, _) = listener.accept().await.unwrap();
        assert!(
            read_headers(&mut conn)
                .await
                .contains(&format!("Bearer {expected}"))
        );
        conn.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
    });
    let prompt = vault.begin(&def.provider).unwrap();
    assert_eq!(vault.form(&prompt.nonce).unwrap(), def);
    assert_eq!(
        vault
            .submit(&prompt.nonce, fields(&secret))
            .await
            .unwrap()
            .status,
        CredentialStatus::Verified
    );
    assert!(matches!(
        vault.submit(&prompt.nonce, fields(&secret)).await,
        Err(VaultError::Expired)
    ));
    assert_eq!(
        prompt.wait().await.unwrap().status,
        CredentialStatus::Verified
    );
    handshake.await.unwrap();
    let env = Vault::new(tmp.path())
        .credentials(&Auth {
            provider: def.provider,
            env_map: BTreeMap::from([("KEY".into(), "ZORNU_CRED_KEY".into())]),
        })
        .unwrap();
    assert!(env["ZORNU_CRED_KEY"].as_str() == secret);
    for file in std::fs::read_dir(tmp.path()).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
    }
    drop(guard);
}

#[tokio::test]
async fn expired_prompt_and_changed_destination_are_rejected_before_handshake() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = Vault::new(tmp.path());
    let mut def = definition(Some("http://127.0.0.1:1/before#local-only".into()));
    vault.define(&def).unwrap();
    let one = vault.begin(&def.provider).unwrap();
    vault
        .tickets
        .lock()
        .unwrap()
        .get_mut(&one.nonce)
        .unwrap()
        .expires = Instant::now();
    assert!(matches!(
        vault.submit(&one.nonce, fields("test")).await,
        Err(VaultError::Expired)
    ));
    let two = vault.begin(&def.provider).unwrap();
    def.handshake.as_mut().unwrap().url = "http://127.0.0.1:1/after".into();
    vault.define(&def).unwrap();
    assert_eq!(
        vault.form(&two.nonce).unwrap().handshake.unwrap().url,
        "http://127.0.0.1:1/before"
    );
    assert!(matches!(
        vault.submit(&two.nonce, fields("test")).await,
        Err(VaultError::Changed)
    ));
    assert!(two.wait().await.is_err());
}

#[test]
fn form_exposes_the_network_host_and_full_request_target() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = Vault::new(tmp.path());
    let def = definition(Some(
        "HTTPS://BÜCHER.example:443/unused/../verify?scope=read%2Fjobs&v=2#local-only".into(),
    ));
    vault.define(&def).unwrap();
    let prompt = vault.begin(&def.provider).unwrap();
    let shown = vault.form(&prompt.nonce).unwrap().handshake.unwrap();
    assert_eq!(
        shown.url,
        "https://xn--bcher-kva.example/verify?scope=read%2Fjobs&v=2"
    );
    assert_eq!(shown.field, "KEY");
    assert_eq!(shown.header, "Authorization");
}

#[tokio::test]
async fn credential_verification_rejects_redirects() {
    let original = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let next = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dest = next.local_addr().unwrap();
    let url = format!("http://{}", original.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut client, _) = original.accept().await.unwrap();
        read_headers(&mut client).await;
        client.write_all(format!("HTTP/1.1 302 Found\r\nLocation: http://{dest}/other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    });
    let spec = CredentialHandshake {
        url,
        header: "X-Api-Key".into(),
        field: "KEY".into(),
    };
    assert!(!verify(&spec, "mock value").await.unwrap());
    server.await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(30), next.accept())
            .await
            .is_err()
    );
}
