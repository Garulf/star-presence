use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
#[cfg(unix)]
use tokio::net::UnixStream as Pipe;
#[cfg(windows)]
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient as Pipe};

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;
const MAX_PAYLOAD: usize = 64 * 1024;

#[cfg(unix)]
async fn open_pipe() -> Result<Pipe> {
    let root = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .into_iter()
        .filter_map(std::env::var_os)
        .find(|path| !path.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/tmp".into());

    for subdir in [
        "",
        "app/com.discordapp.Discord",
        ".flatpak/com.discordapp.Discord/xdg-run",
        "snap.discord",
    ] {
        for index in 0..10 {
            let path = root.join(subdir).join(format!("discord-ipc-{index}"));
            if let Ok(pipe) = Pipe::connect(path).await {
                return Ok(pipe);
            }
        }
    }
    bail!(
        "Discord desktop socket unavailable under {}",
        root.display()
    )
}

#[cfg(windows)]
async fn open_pipe() -> Result<Pipe> {
    for index in 0..10 {
        let path = format!(r"\\?\pipe\discord-ipc-{index}");
        if let Ok(pipe) = ClientOptions::new().open(path) {
            return Ok(pipe);
        }
    }
    bail!("Discord desktop pipe unavailable")
}

pub struct Discord<S = Pipe> {
    pipe: S,
    input: Vec<u8>,
    output: Vec<u8>,
    nonce: u64,
}

impl Discord {
    pub async fn connect(client_id: &str) -> Result<Self> {
        Self::handshake(open_pipe().await?, client_id).await
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> Discord<S> {
    async fn handshake(pipe: S, client_id: &str) -> Result<Self> {
        let mut client = Self {
            pipe,
            input: Vec::with_capacity(1024),
            output: Vec::new(),
            nonce: 0,
        };
        let hello = json!({"v": 1, "client_id": client_id});
        client.send(HANDSHAKE, &serde_json::to_vec(&hello)?).await?;
        ensure!(
            client.receive().await?["evt"] == "READY",
            "Discord did not send READY"
        );
        Ok(client)
    }

    pub async fn set_activity(&mut self, details: &str, state: Option<&str>) -> Result<()> {
        let mut activity = json!({"type": 0, "details": details});
        if let Some(state) = state {
            activity["state"] = json!(state);
        }
        self.update(activity).await
    }

    pub async fn clear_activity(&mut self) -> Result<()> {
        self.update(Value::Null).await
    }

    async fn update(&mut self, activity: Value) -> Result<()> {
        self.nonce += 1;
        let nonce = self.nonce.to_string();
        let command = json!({
            "cmd": "SET_ACTIVITY",
            "args": {"pid": std::process::id(), "activity": activity},
            "nonce": nonce,
        });
        self.send(FRAME, &serde_json::to_vec(&command)?).await?;
        loop {
            let reply = self.receive().await?;
            if reply["nonce"] == nonce && reply["cmd"] == "SET_ACTIVITY" {
                return Ok(());
            }
        }
    }

    pub async fn wait_for_disconnect(&mut self) -> Result<()> {
        loop {
            self.receive().await?;
        }
    }

    // Idle waits can be cancelled partway through a frame or a pong.
    // Keep unfinished reads and writes on the connection across awaits.
    async fn receive(&mut self) -> Result<Value> {
        self.flush().await?;
        loop {
            self.fill(8).await?;
            let opcode = u32::from_le_bytes(self.input[..4].try_into()?);
            let len = u32::from_le_bytes(self.input[4..8].try_into()?) as usize;
            ensure!(len <= MAX_PAYLOAD, "Discord frame exceeds 64 KiB");
            self.fill(8 + len).await?;
            let body: Vec<u8> = self.input.drain(..8 + len).skip(8).collect();
            match opcode {
                PING => self.send(PONG, &body).await?,
                PONG => continue,
                CLOSE | FRAME => {
                    let reply: Value = serde_json::from_slice(&body)?;
                    if opcode == CLOSE || reply["evt"] == "ERROR" {
                        let error = if opcode == CLOSE {
                            &reply
                        } else {
                            &reply["data"]
                        };
                        bail!("Discord error {}: {}", error["code"], error["message"]);
                    }
                    return Ok(reply);
                }
                _ => bail!("Unknown Discord opcode {opcode}"),
            }
        }
    }

    async fn fill(&mut self, size: usize) -> Result<()> {
        while self.input.len() < size {
            ensure!(
                self.pipe.read_buf(&mut self.input).await? > 0,
                "Discord disconnected"
            );
        }
        Ok(())
    }

    async fn send(&mut self, opcode: u32, body: &[u8]) -> Result<()> {
        ensure!(body.len() <= MAX_PAYLOAD, "Discord payload exceeds 64 KiB");
        self.output.extend(opcode.to_le_bytes());
        self.output.extend((body.len() as u32).to_le_bytes());
        self.output.extend_from_slice(body);
        self.flush().await
    }

    async fn flush(&mut self) -> Result<()> {
        while !self.output.is_empty() {
            let n = self.pipe.write(&self.output).await?;
            ensure!(n > 0, "Discord disconnected");
            self.output.drain(..n);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{DuplexStream, duplex};

    fn packet(opcode: u32, value: Value) -> Vec<u8> {
        let body = serde_json::to_vec(&value).unwrap();
        let mut bytes = opcode.to_le_bytes().to_vec();
        bytes.extend((body.len() as u32).to_le_bytes());
        bytes.extend(body);
        bytes
    }

    async fn read_packet(peer: &mut DuplexStream, opcode: u32) -> Value {
        assert_eq!(peer.read_u32_le().await.unwrap(), opcode);
        let len = peer.read_u32_le().await.unwrap() as usize;
        let mut body = vec![0; len];
        peer.read_exact(&mut body).await.unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    async fn connected() -> (Discord<DuplexStream>, DuplexStream) {
        let (pipe, mut peer) = duplex(2048);
        let ready = packet(FRAME, json!({"evt":"READY"}));
        peer.write_all(&ready).await.unwrap();
        let client = Discord::handshake(pipe, "123").await.unwrap();
        assert_eq!(
            read_packet(&mut peer, HANDSHAKE).await,
            json!({"v":1,"client_id":"123"})
        );
        (client, peer)
    }

    #[tokio::test]
    async fn sets_and_clears_the_same_process_activity() {
        let (mut client, mut peer) = connected().await;
        for nonce in ["1", "2"] {
            let ack = packet(FRAME, json!({"cmd":"SET_ACTIVITY", "nonce":nonce}));
            peer.write_all(&ack).await.unwrap();
        }
        client.set_activity("Area18", Some("Aurora")).await.unwrap();
        client.clear_activity().await.unwrap();
        let set = read_packet(&mut peer, FRAME).await;
        assert_eq!(set["cmd"], "SET_ACTIVITY");
        assert_eq!(set["args"]["pid"], std::process::id());
        assert_eq!(
            set["args"]["activity"],
            json!({"type":0, "details":"Area18", "state":"Aurora"})
        );
        let clear = read_packet(&mut peer, FRAME).await;
        assert_eq!(
            clear["args"],
            json!({"pid":std::process::id(), "activity":null})
        );
    }

    #[tokio::test]
    async fn interrupted_idle_read_preserves_fragmented_ping() {
        let (mut client, mut peer) = connected().await;
        let ping = packet(PING, json!({"id":42}));
        peer.write_all(&ping[..10]).await.unwrap();
        tokio::select! {
            biased;
            _ = client.wait_for_disconnect() => panic!("unexpected disconnect"),
            _ = std::future::ready(()) => {}
        }
        peer.write_all(&ping[10..]).await.unwrap();
        peer.shutdown().await.unwrap();
        assert!(client.wait_for_disconnect().await.is_err());
        assert_eq!(read_packet(&mut peer, PONG).await, json!({"id":42}));
    }

    #[tokio::test]
    async fn rejects_invalid_handshake_and_oversize_frame() {
        for bytes in [
            packet(FRAME, json!({"evt":"OTHER"})),
            packet(CLOSE, json!({"code":4000, "message":"Invalid client ID"})),
            [FRAME.to_le_bytes(), u32::MAX.to_le_bytes()].concat(),
        ] {
            let (pipe, mut peer) = duplex(2048);
            peer.write_all(&bytes).await.unwrap();
            assert!(Discord::handshake(pipe, "123").await.is_err());
        }
    }
}
