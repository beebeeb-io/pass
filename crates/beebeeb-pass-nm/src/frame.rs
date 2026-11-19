//! Native-messaging framing: u32 little-endian length, then that many bytes. Used on both the
//! browser's stdio and the pipe.

use std::io::{self, Read, Write};

/// Largest frame either side accepts (64 KiB).
pub const MAX_FRAME: usize = 64 * 1024;

/// Read one frame. `Ok(None)` is a clean end of stream at a frame boundary; a stream that ends inside
/// a header or body, or a length over [`MAX_FRAME`], is an error (the body is not read).
pub fn read<R: Read>(r: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut head = [0u8; 4];
    let mut got = 0;
    while got < head.len() {
        match r.read(&mut head[got..]) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "short frame header",
                ));
            }
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let len = u32::from_le_bytes(head) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    Ok(Some(body))
}

/// Write one frame and flush.
pub fn write<W: Write>(w: &mut W, body: &[u8]) -> io::Result<()> {
    if body.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "frame too large",
        ));
    }
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    w.write_all(&out)?;
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut buf = Vec::new();
        write(&mut buf, b"{\"t\":\"x\"}").unwrap();
        write(&mut buf, b"").unwrap();
        let mut r = &buf[..];
        assert_eq!(read(&mut r).unwrap().unwrap(), b"{\"t\":\"x\"}");
        assert_eq!(read(&mut r).unwrap().unwrap(), b"");
        assert!(read(&mut r).unwrap().is_none());
    }

    #[test]
    fn max_size_ok_oversize_refused() {
        let mut buf = Vec::new();
        write(&mut buf, &vec![7u8; MAX_FRAME]).unwrap();
        assert_eq!(read(&mut &buf[..]).unwrap().unwrap().len(), MAX_FRAME);
        assert!(write(&mut Vec::new(), &vec![0u8; MAX_FRAME + 1]).is_err());
        let hdr = ((MAX_FRAME + 1) as u32).to_le_bytes();
        assert_eq!(
            read(&mut &hdr[..]).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn short_reads_refused() {
        assert_eq!(
            read(&mut &[1u8, 0][..]).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        let mut buf = Vec::new();
        write(&mut buf, b"abcdef").unwrap();
        buf.truncate(7);
        assert!(read(&mut &buf[..]).is_err());
    }
}
