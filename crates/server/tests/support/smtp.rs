use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub async fn receive(listener: tokio::net::TcpListener) -> Vec<u8> {
    let (stream, _) = listener.accept().await.unwrap();
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    writer.write_all(b"220 localhost ESMTP\r\n").await.unwrap();
    let mut message = Vec::new();
    let mut data = false;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await.unwrap() == 0 {
            break;
        }
        if data {
            if line == ".\r\n" {
                writer.write_all(b"250 queued\r\n").await.unwrap();
                break;
            }
            message.extend_from_slice(line.as_bytes());
            continue;
        }
        let command = line.split_whitespace().next().unwrap_or_default();
        match command.to_ascii_uppercase().as_str() {
            "EHLO" | "HELO" => writer
                .write_all(b"250-localhost\r\n250 8BITMIME\r\n")
                .await
                .unwrap(),
            "MAIL" | "RCPT" => writer.write_all(b"250 ok\r\n").await.unwrap(),
            "DATA" => {
                writer.write_all(b"354 end with dot\r\n").await.unwrap();
                data = true;
            }
            _ => writer.write_all(b"250 ok\r\n").await.unwrap(),
        }
    }
    message
}
