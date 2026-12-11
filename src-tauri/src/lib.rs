use base64::{engine::general_purpose::STANDARD, Engine};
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

/// Cetak teks/struk ke printer thermal (ESC/POS) lewat port 9100.
#[tauri::command]
fn print_text(host: String, port: u16, text: String, cut: bool) -> Result<String, String> {
    let mut s = connect(&host, port)?;
    let mut buf: Vec<u8> = vec![0x1B, 0x40]; // ESC @ : reset printer
    buf.extend_from_slice(text.replace('\n', "\r\n").as_bytes());
    buf.extend_from_slice(b"\r\n\r\n\r\n");
    if cut {
        buf.extend_from_slice(&[0x1D, 0x56, 0x42, 0x00]); // GS V B 0 : potong kertas
    }
    s.write_all(&buf).map_err(|e| format!("Gagal mengirim data: {e}"))?;
    s.flush().ok();
    Ok("Terkirim ke printer".into())
}

fn ipp_attr(out: &mut Vec<u8>, tag: u8, name: &str, value: &str) {
    out.push(tag);
    out.extend_from_slice(&(name.len() as u16).to_be_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(&(value.len() as u16).to_be_bytes());
    out.extend_from_slice(value.as_bytes());
}

/// Cetak PDF/JPEG/PNG ke printer WiFi/LAN lewat protokol IPP (Print-Job).
#[tauri::command]
fn print_ipp(host: String, port: u16, mime: String, data_b64: String) -> Result<String, String> {
    let doc = STANDARD.decode(data_b64).map_err(|e| format!("File rusak: {e}"))?;
    let uri = format!("ipp://{host}:{port}/ipp/print");

    let mut body: Vec<u8> = vec![0x02, 0x00, 0x00, 0x02, 0, 0, 0, 1, 0x01]; // v2.0, Print-Job, id 1
    ipp_attr(&mut body, 0x47, "attributes-charset", "utf-8");
    ipp_attr(&mut body, 0x48, "attributes-natural-language", "en");
    ipp_attr(&mut body, 0x45, "printer-uri", &uri);
    ipp_attr(&mut body, 0x42, "requesting-user-name", "mudahprint");
    ipp_attr(&mut body, 0x49, "document-format", &mime);
    body.push(0x03); // end-of-attributes
    body.extend_from_slice(&doc);

    let mut s = connect(&host, port)?;
    let head = format!(
        "POST /ipp/print HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/ipp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).and_then(|_| s.write_all(&body))
        .map_err(|e| format!("Gagal mengirim dokumen: {e}"))?;

    let mut resp = Vec::new();
    s.read_to_end(&mut resp).ok();
    let pos = resp.windows(4).position(|w| w == b"\r\n\r\n").ok_or("Printer tidak membalas")? + 4;
    let ipp = &resp[pos..];
    if ipp.len() < 4 {
        return Err("Balasan printer tidak lengkap".into());
    }
    let status = u16::from_be_bytes([ipp[2], ipp[3]]);
    if status < 0x0100 {
        Ok("Dokumen dikirim ke antrean printer".into())
    } else {
        Err(format!("Printer menolak (kode IPP 0x{status:04x}). Coba format PDF atau JPEG."))
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![print_text, print_ipp])
        .run(tauri::generate_context!())
        .expect("gagal menjalankan aplikasi");
}
