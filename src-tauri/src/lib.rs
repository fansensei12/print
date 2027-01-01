use base64::{engine::general_purpose::STANDARD as B64, Engine};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

fn connect(host: &str, port: u16) -> Result<TcpStream, String> {
    let addr = format!("{host}:{port}")
        .to_socket_addrs()
        .map_err(|e| format!("Alamat tidak valid: {e}"))?
        .next()
        .ok_or("Alamat tidak ditemukan")?;
    let s = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
        .map_err(|e| format!("Tidak bisa terhubung ke printer ({host}:{port}): {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(30))).ok();
    s.set_write_timeout(Some(Duration::from_secs(30))).ok();
    Ok(s)
}

fn escpos(text: &str, cut: bool) -> Vec<u8> {
    let mut b: Vec<u8> = vec![0x1B, 0x40]; // ESC @ : reset printer
    b.extend_from_slice(text.replace('\n', "\r\n").as_bytes());
    b.extend_from_slice(b"\r\n\r\n\r\n");
    if cut {
        b.extend_from_slice(&[0x1D, 0x56, 0x42, 0x00]); // potong kertas
    }
    b
}

fn ipp_attr(out: &mut Vec<u8>, tag: u8, name: &str, value: &str) {
    out.push(tag);
    out.extend_from_slice(&(name.len() as u16).to_be_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(&(value.len() as u16).to_be_bytes());
    out.extend_from_slice(value.as_bytes());
}

/// Bangun permintaan HTTP+IPP (Print-Job) lengkap.
fn ipp_http(hostport: &str, mime: &str, doc: &[u8]) -> Vec<u8> {
    let uri = format!("ipp://{hostport}/ipp/print");
    let mut body: Vec<u8> = vec![0x02, 0x00, 0x00, 0x02, 0, 0, 0, 1, 0x01];
    ipp_attr(&mut body, 0x47, "attributes-charset", "utf-8");
    ipp_attr(&mut body, 0x48, "attributes-natural-language", "en");
    ipp_attr(&mut body, 0x45, "printer-uri", &uri);
    ipp_attr(&mut body, 0x42, "requesting-user-name", "mudahprint");
    ipp_attr(&mut body, 0x49, "document-format", mime);
    body.push(0x03);
    body.extend_from_slice(doc);
    let mut req = format!(
        "POST /ipp/print HTTP/1.1\r\nHost: {hostport}\r\nContent-Type: application/ipp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    req.extend(body);
    req
}

fn ipp_result(resp: &[u8]) -> Result<String, String> {
    let p = resp.windows(4).position(|w| w == b"\r\n\r\n").ok_or("Printer tidak membalas")? + 4;
    let head = String::from_utf8_lossy(&resp[..p]).to_lowercase();
    let mut ipp = &resp[p..];
    if head.contains("chunked") {
        if let Some(n) = ipp.windows(2).position(|w| w == b"\r\n") {
            ipp = &ipp[n + 2..];
        }
    }
    if ipp.len() < 4 {
        return Err("Balasan printer tidak lengkap".into());
    }
    let st = u16::from_be_bytes([ipp[2], ipp[3]]);
    if st < 0x0100 {
        Ok("Dokumen dikirim ke antrean printer".into())
    } else {
        Err(format!("Printer menolak (kode IPP 0x{st:04x}). Coba format PDF atau JPEG."))
    }
}

/// Cetak teks/struk (ESC/POS) lewat jaringan, port 9100.
#[tauri::command]
fn print_text(host: String, port: u16, text: String, cut: bool) -> Result<String, String> {
    let mut s = connect(&host, port)?;
    s.write_all(&escpos(&text, cut)).map_err(|e| format!("Gagal mengirim data: {e}"))?;
    s.flush().ok();
    Ok("Terkirim ke printer".into())
}

/// Cetak PDF/JPEG/PNG lewat jaringan (IPP).
#[tauri::command]
fn print_ipp(host: String, port: u16, mime: String, data_b64: String) -> Result<String, String> {
    let doc = B64.decode(data_b64).map_err(|e| format!("File rusak: {e}"))?;
    let req = ipp_http(&format!("{host}:{port}"), &mime, &doc);
    let mut s = connect(&host, port)?;
    s.write_all(&req).map_err(|e| format!("Gagal mengirim dokumen: {e}"))?;
    let mut resp = Vec::new();
    s.read_to_end(&mut resp).ok();
    ipp_result(&resp)
}

// ---- Pembantu untuk mode kabel USB (pengiriman dilakukan jembatan Kotlin) ----
#[tauri::command]
fn escpos_b64(text: String, cut: bool) -> String {
    B64.encode(escpos(&text, cut))
}

#[tauri::command]
fn ipp_request_b64(mime: String, data_b64: String) -> Result<String, String> {
    let doc = B64.decode(data_b64).map_err(|e| format!("File rusak: {e}"))?;
    Ok(B64.encode(ipp_http("localhost", &mime, &doc)))
}

#[tauri::command]
fn ipp_result_b64(resp_b64: String) -> Result<String, String> {
    ipp_result(&B64.decode(resp_b64).map_err(|e| e.to_string())?)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![print_text, print_ipp, escpos_b64, ipp_request_b64, ipp_result_b64])
        .run(tauri::generate_context!())
        .expect("gagal menjalankan aplikasi");
}
