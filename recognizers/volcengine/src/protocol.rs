use anyhow::{bail, Context, Result};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use serde::Deserialize;
use serde_json::json;
use std::io::{Read, Write};

pub const SAMPLE_RATE: u32 = 16_000;
pub const PACKET_SAMPLES: usize = SAMPLE_RATE as usize / 5;
pub const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

const FULL_CLIENT_REQUEST: u8 = 1;
const AUDIO_ONLY_REQUEST: u8 = 2;
const FULL_SERVER_RESPONSE: u8 = 9;
const SERVER_ERROR: u8 = 15;
const FLAG_SEQUENCE: u8 = 1;
const FLAG_LAST_PACKET: u8 = 2;
const SERIAL_JSON: u8 = 1;
const COMPRESS_GZIP: u8 = 1;

fn frame(kind: u8, flags: u8, serialization: u8, payload: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(payload)?;
    let compressed = encoder.finish()?;
    let length = u32::try_from(compressed.len())?;
    let mut frame = Vec::with_capacity(8 + compressed.len());
    frame.extend_from_slice(&[
        0x11,
        kind << 4 | flags,
        serialization << 4 | COMPRESS_GZIP,
        0,
    ]);
    frame.extend_from_slice(&length.to_be_bytes());
    frame.extend_from_slice(&compressed);
    Ok(frame)
}

pub fn start(language: Option<&str>, use_itn: bool) -> Result<Vec<u8>> {
    let mut payload = json!({
        "user": { "uid": "nowsub" },
        "audio": {
            "format": "pcm",
            "codec": "raw",
            "rate": SAMPLE_RATE,
            "bits": 16,
            "channel": 1
        },
        "request": {
            "model_name": "bigmodel",
            "enable_itn": use_itn,
            "enable_punc": true,
            "enable_ddc": false,
            "result_type": "full"
        }
    });
    if let Some(language) = language {
        payload["audio"]["language"] = language.into();
    }
    frame(
        FULL_CLIENT_REQUEST,
        0,
        SERIAL_JSON,
        &serde_json::to_vec(&payload)?,
    )
}

pub fn audio(samples: &[f32], last: bool) -> Result<Vec<u8>> {
    let mut pcm = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        let sample = (sample.clamp(-1.0, 1.0) * 32768.0).round() as i16;
        pcm.extend_from_slice(&sample.to_le_bytes());
    }
    frame(
        AUDIO_ONLY_REQUEST,
        if last { FLAG_LAST_PACKET } else { 0 },
        0,
        &pcm,
    )
}

#[derive(Deserialize)]
struct ResultText {
    text: Option<String>,
}

#[derive(Deserialize)]
struct ResponseBody {
    result: Option<ResultText>,
}

pub struct Response {
    pub text: Option<String>,
    pub last: bool,
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32> {
    let bytes = bytes
        .get(offset..offset + 4)
        .context("火山引擎响应长度不足")?;
    Ok(u32::from_be_bytes(bytes.try_into()?))
}

pub fn response(bytes: &[u8]) -> Result<Response> {
    if bytes.len() < 4 || bytes[0] >> 4 != 1 || bytes[0] & 0b1111 == 0 {
        bail!("火山引擎响应头无效");
    }
    let mut offset = usize::from(bytes[0] & 0b1111) * 4;
    let flags = bytes[1] & 0b1111;
    match bytes[1] >> 4 {
        SERVER_ERROR => bail!("火山引擎错误码 {}", read_u32(bytes, offset)?),
        FULL_SERVER_RESPONSE => {}
        _ => bail!("火山引擎响应类型无效"),
    }
    if flags & FLAG_SEQUENCE != 0 {
        offset += 4;
    }
    let length = read_u32(bytes, offset)? as usize;
    let payload = bytes
        .get(offset + 4..)
        .filter(|payload| payload.len() == length)
        .context("火山引擎响应长度不匹配")?;
    if bytes[2] >> 4 != SERIAL_JSON {
        bail!("火山引擎响应编码无效");
    }
    let decoded;
    let payload = match bytes[2] & 0b1111 {
        0 => payload,
        COMPRESS_GZIP => {
            let mut result = Vec::new();
            GzDecoder::new(payload)
                .take(MAX_RESPONSE_BYTES as u64 + 1)
                .read_to_end(&mut result)?;
            if result.len() > MAX_RESPONSE_BYTES {
                bail!("火山引擎响应超过长度限制");
            }
            decoded = result;
            &decoded
        }
        _ => bail!("火山引擎响应压缩方式无效"),
    };
    let body: ResponseBody =
        serde_json::from_slice(payload).context("火山引擎响应的 JSON 格式无效")?;
    Ok(Response {
        text: body.result.and_then(|result| result.text),
        last: flags & FLAG_LAST_PACKET != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_language_and_little_endian_pcm() -> Result<()> {
        let request = start(Some("yue-CN"), false)?;
        assert_eq!(&request[..4], &[0x11, 0x10, 0x11, 0]);
        let payload: serde_json::Value = serde_json::from_reader(GzDecoder::new(&request[8..]))?;
        assert_eq!(payload["audio"]["language"], "yue-CN");
        assert_eq!(payload["audio"]["rate"], 16_000);
        assert_eq!(payload["request"]["enable_itn"], false);

        let auto = start(None, true)?;
        let payload: serde_json::Value = serde_json::from_reader(GzDecoder::new(&auto[8..]))?;
        assert!(payload["audio"].get("language").is_none());

        let packet = audio(&[-1.0, 0.0, 1.0, f32::NAN], true)?;
        assert_eq!(&packet[..4], &[0x11, 0x22, 1, 0]);
        let mut pcm = Vec::new();
        GzDecoder::new(&packet[8..]).read_to_end(&mut pcm)?;
        assert_eq!(pcm, &[0, 128, 0, 0, 255, 127, 0, 0]);
        Ok(())
    }

    #[test]
    fn reads_final_response_with_sequence_and_rejects_truncation() -> Result<()> {
        let mut packet = frame(
            FULL_SERVER_RESPONSE,
            FLAG_LAST_PACKET | FLAG_SEQUENCE,
            SERIAL_JSON,
            br#"{"result":{"text":"Hello."}}"#,
        )?;
        packet.splice(4..4, (-3_i32).to_be_bytes());
        let parsed = response(&packet)?;
        assert!(parsed.last);
        assert_eq!(parsed.text.as_deref(), Some("Hello."));
        packet.pop();
        assert!(response(&packet).is_err());
        Ok(())
    }

    #[test]
    fn reads_server_error_without_logging_response_payload() {
        let packet = [0x11, 0xf0, 0x10, 0, 0, 0, 0, 42, 0, 0, 0, 3, 97, 98, 99];
        let error = response(&packet).err().unwrap().to_string();
        assert!(error.ends_with("42"));
    }
}
