//! Exercise SSH multiplexing on one in-memory transport. No OS shell, SSH
//! daemon, credentials, sockets, or user files are involved.

use std::{sync::Arc, time::Duration};

use russh::{
    Channel, ChannelId, ChannelMsg, ChannelOpenFailure, Disconnect, client,
    keys::{Algorithm, PrivateKey, PublicKey, PublicKeyOrCertificate},
    server,
};
use russh_sftp::{
    client::SftpSession,
    protocol::{FileAttributes, Handle, OpenFlags, SftpHandle, SftpString, Status, StatusCode},
};
use tokio::{io::duplex, sync::oneshot, time::timeout};

const FILE: &str = "/传输.bin";
const LIMIT: Duration = Duration::from_secs(10);

struct Client(PublicKey);

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(matches!(key, PublicKeyOrCertificate::PublicKey { key, .. } if key == &self.0))
    }
}

#[derive(Default)]
struct Server {
    shell: Option<ChannelId>,
    pending: Option<Channel<server::Msg>>,
    upload: Option<Upload>,
}

impl server::Handler for Server {
    type Error = russh::Error;

    async fn auth_none(&mut self, user: &str) -> Result<server::Auth, Self::Error> {
        Ok(if user == "tem-test" {
            server::Auth::Accept
        } else {
            server::Auth::reject()
        })
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if self.shell.is_some() && self.upload.is_none() {
            reply.reject(ChannelOpenFailure::ResourceShortage).await;
        } else {
            self.pending = Some(channel);
            reply.accept().await;
        }
        Ok(())
    }

    async fn shell_request(
        &mut self,
        id: ChannelId,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.shell = Some(id);
        session.channel_success(id)
    }

    async fn data(
        &mut self,
        id: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if self.shell == Some(id) {
            // This fixture implements exactly one command, never executing host programs.
            let output = data.strip_prefix(b"echo ").expect("expected echo");
            session.data(id, output.to_vec())?;
        }
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if name != "sftp" {
            return session.channel_failure(id);
        }
        let channel = self.pending.take().unwrap();
        assert_eq!(channel.id(), id);
        session.channel_success(id)?;
        russh_sftp::server::run(channel.into_stream(), self.upload.take().unwrap()).await;
        Ok(())
    }
}

struct Upload {
    pause: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
    bytes: Vec<u8>,
    saved: Option<oneshot::Sender<Vec<u8>>>,
}

fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    }
}

impl russh_sftp::server::Handler for Upload {
    type Error = StatusCode;

    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn open(
        &mut self,
        id: u32,
        filename: SftpString,
        flags: OpenFlags,
        _: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        assert_eq!(filename.as_bytes(), FILE.as_bytes());
        assert!(flags.contains(OpenFlags::CREATE | OpenFlags::WRITE));
        Ok(Handle {
            id,
            handle: filename.into(),
        })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusCode> {
        assert_eq!(handle.as_bytes(), FILE.as_bytes());
        assert_eq!(offset, self.bytes.len() as u64);
        self.bytes.extend(data);
        if let Some((started, resume)) = self.pause.take() {
            started.send(()).unwrap();
            resume.await.unwrap();
        }
        Ok(ok(id))
    }

    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
        let bytes = std::mem::take(&mut self.bytes);
        self.saved.take().unwrap().send(bytes).unwrap();
        Ok(ok(id))
    }
}

struct Connection {
    server: server::RunningSession<Server>,
    client: client::Handle<Client>,
    shell: Channel<client::Msg>,
}

impl Connection {
    async fn open(upload: Option<Upload>) -> Self {
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let peer = Client(key.public_key().clone());
        let config = server::Config {
            keys: vec![key],
            ..Default::default()
        };
        let handler = Server {
            upload,
            ..Default::default()
        };
        let (a, b) = duplex(256 * 1024);
        let (server, client) = tokio::join!(
            server::run_stream(Arc::new(config), a, handler),
            client::connect_stream(Arc::new(client::Config::default()), b, peer),
        );
        let server = server.unwrap();
        let mut client = client.unwrap();
        assert!(
            client
                .authenticate_none("tem-test")
                .await
                .unwrap()
                .success()
        );
        let mut shell = client.channel_open_session().await.unwrap();
        shell.request_shell(true).await.unwrap();
        assert!(matches!(shell.wait().await, Some(ChannelMsg::Success)));
        Self {
            server,
            client,
            shell,
        }
    }

    async fn echo(&mut self, message: &str) {
        let command = format!("echo {message}\n");
        self.shell.data_bytes(command.into_bytes()).await.unwrap();
        let Some(ChannelMsg::Data { data }) = self.shell.wait().await else {
            panic!("expected shell output");
        };
        assert_eq!(&data[..], format!("{message}\n").as_bytes());
    }

    async fn close(self) {
        self.server
            .handle()
            .disconnect(Disconnect::ByApplication, "done".into(), "en".into())
            .await
            .unwrap();
        self.client.await.unwrap();
        self.server.await.unwrap();
    }
}

#[tokio::test]
async fn shell_responds_while_sftp_write_is_pending() {
    timeout(LIMIT, async {
        let (started, writing) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        let (saved, contents) = oneshot::channel();
        let mut connection = Connection::open(Some(Upload {
            pause: Some((started, paused)),
            bytes: Vec::new(),
            saved: Some(saved),
        }))
        .await;

        let mut channel = connection.client.channel_open_session().await.unwrap();
        assert_ne!(channel.id(), connection.shell.id());
        channel.request_subsystem(true, "sftp").await.unwrap();
        assert!(matches!(channel.wait().await, Some(ChannelMsg::Success)));
        let sftp = SftpSession::new(channel.into_stream()).await.unwrap();
        let payload: Vec<_> = (0..=255u8).cycle().take(128 * 1024).collect();

        // The server cannot acknowledge its first WRITE until echo has returned.
        let (result, ()) = tokio::join!(sftp.write(FILE, &payload), async {
            writing.await.unwrap();
            connection.echo("传输中").await;
            resume.send(()).unwrap();
        });
        result.unwrap();
        assert_eq!(contents.await.unwrap(), payload);
        sftp.close().await.unwrap();
        connection.echo("传输结束").await;
        connection.close().await;
    })
    .await
    .expect("SSH shell or SFTP stalled on a shared connection");
}

#[tokio::test]
async fn rejected_second_channel_keeps_original_shell_usable() {
    timeout(LIMIT, async {
        let mut connection = Connection::open(None).await;
        connection.echo("before").await;
        assert!(matches!(
            connection.client.channel_open_session().await,
            Err(russh::Error::ChannelOpenFailure(
                ChannelOpenFailure::ResourceShortage
            ))
        ));
        connection.echo("after").await;
        connection.close().await;
    })
    .await
    .expect("SSH shell stalled after channel rejection");
}
