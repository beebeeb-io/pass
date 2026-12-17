//! The camera scan of the approve entry: reads the QR a new device shows. macOS uses AVFoundation (the platform's
//! capture API); other systems answer `Unsupported` and the person types the codes. The camera is touched only when
//! the person presses "Scan with camera", and stops as soon as a code is read, the person stops, or the screen is left.
//! `scan` blocks: run it on a worker thread.

use std::sync::atomic::AtomicBool;

// Only the macOS path builds these; elsewhere `scan` answers `Unsupported`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub enum Scan {
    /// The text of the first QR seen.
    Found(String),
    /// The person (or the system policy) refused the camera.
    Denied,
    /// No camera on this computer.
    NoCamera,
    /// Stopped by the person.
    Cancelled,
    /// This platform has no camera path yet.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Unsupported,
}

#[cfg(any(target_os = "macos", test))]
/// Reads a QR from a grey image of `w` x `h` pixels, `stride` bytes per row (luma only).
pub fn decode_luma(luma: &[u8], w: usize, h: usize, stride: usize) -> Option<String> {
    if w == 0 || h == 0 || luma.len() < stride * (h - 1) + w {
        return None;
    }
    let mut img = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| luma[y * stride + x]);
    img.detect_grids()
        .into_iter()
        .find_map(|g| g.decode().ok().map(|(_, text)| text))
}

#[cfg(target_os = "macos")]
pub fn scan(cancel: &AtomicBool) -> Scan {
    mac::scan(cancel)
}

#[cfg(not(target_os = "macos"))]
pub fn scan(_cancel: &AtomicBool) -> Scan {
    Scan::Unsupported
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{decode_luma, Scan};
    use block2::RcBlock;
    use dispatch2::DispatchQueue;
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, NSObjectProtocol, ProtocolObject};
    use objc2::{define_class, msg_send, AnyThread, DefinedClass};
    use objc2_av_foundation::{
        AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput, AVCaptureOutput,
        AVCaptureSession, AVCaptureSessionPreset640x480, AVCaptureVideoDataOutput,
        AVCaptureVideoDataOutputSampleBufferDelegate, AVMediaTypeVideo,
    };
    use objc2_core_media::CMSampleBuffer;
    use objc2_core_video::{
        CVPixelBufferGetBaseAddress, CVPixelBufferGetBaseAddressOfPlane,
        CVPixelBufferGetBytesPerRow, CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight,
        CVPixelBufferGetHeightOfPlane, CVPixelBufferGetPixelFormatType, CVPixelBufferGetPlaneCount,
        CVPixelBufferGetWidth, CVPixelBufferGetWidthOfPlane, CVPixelBufferLockBaseAddress,
        CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    };
    use objc2_foundation::NSObject;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    struct Ivars {
        found: Arc<Mutex<Option<String>>>,
        last: Mutex<Instant>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "BeebeebPassQrDelegate"]
        #[ivars = Ivars]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Delegate {
            #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
            fn did_output(
                &self,
                _output: &AVCaptureOutput,
                buffer: &CMSampleBuffer,
                _connection: &AVCaptureConnection,
            ) {
                let iv = self.ivars();
                {
                    // At most four reads a second: decoding a frame is the costly part.
                    let mut last = iv
                        .last
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if last.elapsed() < Duration::from_millis(250) {
                        return;
                    }
                    *last = Instant::now();
                }
                if std::env::var_os("BEEBEEB_CAMERA_LOG").is_some() {
                    eprintln!("camera: frame");
                }
                let read =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read_frame(buffer)));
                if let Ok(Some(text)) = read {
                    *iv.found
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(text);
                }
            }
        }
    );

    /// Luma of the frame: plane 0 of a bi-planar YpCbCr buffer (the camera's usual format), or the green channel of
    /// a packed 32-bit one.
    fn read_frame(buffer: &CMSampleBuffer) -> Option<String> {
        // SAFETY: the pixel buffer is locked read-only while its bytes are read, then unlocked; the slice does not outlive that.
        unsafe {
            let image = buffer.image_buffer()?;
            let flags = CVPixelBufferLockFlags::ReadOnly;
            if CVPixelBufferLockBaseAddress(&image, flags) != 0 {
                return None;
            }
            let out = if CVPixelBufferGetPlaneCount(&image) > 0 {
                let (w, h) = (
                    CVPixelBufferGetWidthOfPlane(&image, 0),
                    CVPixelBufferGetHeightOfPlane(&image, 0),
                );
                let stride = CVPixelBufferGetBytesPerRowOfPlane(&image, 0);
                let p = CVPixelBufferGetBaseAddressOfPlane(&image, 0) as *const u8;
                if p.is_null() {
                    None
                } else {
                    decode_luma(std::slice::from_raw_parts(p, stride * h), w, h, stride)
                }
            } else {
                // Packed formats: (bytes per pixel, offset of the luma byte). 2vuy = UYVY, yuvs = YUYV, BGRA.
                let (step, off) = match CVPixelBufferGetPixelFormatType(&image) {
                    0x3276_7579 => (2, 1),
                    0x7975_7673 => (2, 0),
                    0x4247_5241 => (4, 1),
                    _ => (0, 0),
                };
                let (w, h) = (
                    CVPixelBufferGetWidth(&image),
                    CVPixelBufferGetHeight(&image),
                );
                let stride = CVPixelBufferGetBytesPerRow(&image);
                let p = CVPixelBufferGetBaseAddress(&image) as *const u8;
                if p.is_null() || step == 0 || stride < w * step {
                    None
                } else {
                    let raw = std::slice::from_raw_parts(p, stride * h);
                    let mut luma = vec![0u8; w * h];
                    for y in 0..h {
                        for x in 0..w {
                            luma[y * w + x] = raw[y * stride + x * step + off];
                        }
                    }
                    decode_luma(&luma, w, h, w)
                }
            };
            CVPixelBufferUnlockBaseAddress(&image, flags);
            out
        }
    }

    /// 0 not asked yet, 1 restricted, 2 denied, 3 allowed (AVAuthorizationStatus).
    fn status() -> isize {
        // SAFETY: plain class method with a constant media type.
        unsafe {
            match AVMediaTypeVideo {
                Some(t) => AVCaptureDevice::authorizationStatusForMediaType(t).0,
                None => 2,
            }
        }
    }

    pub fn scan(cancel: &AtomicBool) -> Scan {
        let Some(video) = (unsafe { AVMediaTypeVideo }) else {
            return Scan::NoCamera;
        };
        if status() == 0 {
            // The system asks the person here (the usage text is in Info.plist); wait for the answer.
            let (tx, rx) = mpsc::channel::<bool>();
            let block = RcBlock::new(move |granted: Bool| {
                let _ = tx.send(granted.as_bool());
            });
            // SAFETY: the completion handler is a block that only sends on a channel.
            unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(video, &block) };
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Scan::Cancelled;
                }
                match rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(true) => break,
                    Ok(false) => return Scan::Denied,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => return Scan::Denied,
                }
            }
        }
        match status() {
            3 => {}
            _ => return Scan::Denied,
        }
        // SAFETY: AVFoundation capture objects are created, wired and stopped from this one worker thread; the delegate
        // runs on its own serial queue and only writes the shared `found` slot.
        unsafe {
            let Some(device) = AVCaptureDevice::defaultDeviceWithMediaType(video) else {
                return Scan::NoCamera;
            };
            let Ok(input) = AVCaptureDeviceInput::deviceInputWithDevice_error(&device) else {
                return Scan::Denied;
            };
            let session = AVCaptureSession::new();
            session.setSessionPreset(AVCaptureSessionPreset640x480);
            if !session.canAddInput(&input) {
                return Scan::NoCamera;
            }
            session.addInput(&input);
            let output = AVCaptureVideoDataOutput::new();
            output.setAlwaysDiscardsLateVideoFrames(true);
            let found = Arc::new(Mutex::new(None));
            let delegate = Delegate::alloc().set_ivars(Ivars {
                found: found.clone(),
                last: Mutex::new(Instant::now() - Duration::from_secs(1)),
            });
            let delegate: Retained<Delegate> = msg_send![super(delegate), init];
            let queue = DispatchQueue::new("io.beebeeb.pass.camera", None);
            output.setSampleBufferDelegate_queue(
                Some(ProtocolObject::from_ref(&*delegate)),
                Some(&queue),
            );
            if !session.canAddOutput(&output) {
                return Scan::NoCamera;
            }
            session.addOutput(&output);
            session.startRunning();
            let result = loop {
                if cancel.load(Ordering::Relaxed) {
                    break Scan::Cancelled;
                }
                if let Some(text) = found
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take()
                {
                    break Scan::Found(text);
                }
                std::thread::sleep(Duration::from_millis(100));
            };
            session.stopRunning();
            output.setSampleBufferDelegate_queue(None, None);
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A QR drawn as grey pixels (scale 4, quiet zone 4 modules, light = 255) reads back to its text, with a row stride
    /// wider than the image as camera buffers have.
    #[test]
    fn a_qr_round_trips_through_grey_pixels() {
        let text = "beebeeb-link:Zm9vYmFy";
        let code = qrcode::QrCode::new(text.as_bytes()).unwrap();
        let n = code.width();
        let (scale, quiet) = (4, 4);
        let side = (n + 2 * quiet) * scale;
        let stride = side + 16;
        let mut px = vec![255u8; stride * side];
        for y in 0..n {
            for x in 0..n {
                if code[(x, y)] == qrcode::Color::Dark {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            px[((y + quiet) * scale + dy) * stride + (x + quiet) * scale + dx] = 0;
                        }
                    }
                }
            }
        }
        assert_eq!(decode_luma(&px, side, side, stride).as_deref(), Some(text));
    }

    #[test]
    fn noise_and_empty_frames_read_nothing() {
        assert_eq!(decode_luma(&[0; 10], 5, 2, 5), None);
        assert_eq!(decode_luma(&[], 0, 0, 0), None);
        let flat = vec![128u8; 64 * 64];
        assert_eq!(decode_luma(&flat, 64, 64, 64), None);
    }
}
