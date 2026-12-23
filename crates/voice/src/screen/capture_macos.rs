// RustCord Mac addition; MIT OR Apache-2.0 like the rest of the crate.
//! Native macOS screen & window capture + system/per-app audio via ScreenCaptureKit
//! (macOS 12.3+ for video, macOS 13.0+ for audio — zero virtual audio driver needed).
//!
//! Delivers top-down 32BGRA `RawFrame`s and 48 kHz interleaved stereo `f32` `AudioChunk`s
//! into the exact same capture queues Windows uses, so preview, pacing, bitrate adaptation
//! and VideoToolbox/OpenH264 encoding are completely shared.
#![allow(unsafe_code, unsafe_op_in_unsafe_fn)]

use super::{AudioChunk, MAX_AUDIO_SAMPLES, MAX_RAW_BYTES, NativeSource, RawFrame, Settings, SourceId};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::{
    AnyThread, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol},
};
use objc2_core_graphics::{
    CGDisplayBounds, CGDisplayCreateImage, CGImageGetBytesPerRow,
    CGImageGetDataProvider, CGImageGetHeight, CGImageGetWidth, CGDataProviderCopyData,
    CGMainDisplayID, CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess,
};
use objc2_core_media::{
    CMAudioFormatDescriptionGetStreamBasicDescription, CMSampleBuffer,
    CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer, CMSampleBufferGetFormatDescription,
    CMSampleBufferGetImageBuffer, CMTimeMake,
};
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_32BGRA, kCVReturnSuccess,
};
use objc2_foundation::{NSArray, NSError, NSString};
use std::{
    ptr::{self, NonNull},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    time::Duration,
};

#[link(name = "ScreenCaptureKit", kind = "framework")]
unsafe extern "C" {}

const DENIED: &str =
    "RustCord Mac needs Screen Recording permission: allow it in System Settings → Privacy & Security → Screen & System Audio Recording";
const UNAVAILABLE: &str = "ScreenCaptureKit screen sharing is unavailable on this Mac";
const NOT_FOUND: &str = "The selected screen or window is no longer available";
const START_FAILED: &str = "Could not start screen sharing on macOS";

/// Chosen per-app audio filter (macOS ScreenCaptureKit): `None` captures all apps except RustCord Mac.
static CHOSEN_AUDIO_APPS: Mutex<Option<Vec<String>>> = Mutex::new(None);

pub(crate) fn audio_apps() -> Vec<String> {
    fetch_shareable_content()
        .map(|content| unsafe {
            let apps: Retained<NSArray<AnyObject>> = msg_send![&*content, applications];
            let my_pid = std::process::id() as i32;
            let mut names = Vec::new();
            for i in 0..apps.count() {
                let app = apps.objectAtIndex(i);
                let pid: i32 = msg_send![&*app, processID];
                if pid == my_pid {
                    continue;
                }
                let name: Option<Retained<NSString>> = msg_send![&*app, applicationName];
                if let Some(n) = name {
                    let s = n.to_string();
                    if !s.is_empty() && !names.contains(&s) {
                        names.push(s);
                    }
                }
            }
            names.sort();
            names
        })
        .unwrap_or_default()
}

pub(crate) fn set_audio_apps(apps: Option<Vec<String>>) {
    if let Ok(mut guard) = CHOSEN_AUDIO_APPS.lock() {
        *guard = apps;
    }
}

pub(crate) fn chosen_audio_apps() -> Option<Vec<String>> {
    CHOSEN_AUDIO_APPS.lock().ok().and_then(|g| g.clone())
}

pub(crate) struct Outputs {
    pub frames: SyncSender<RawFrame>,
    pub recycle: Receiver<Vec<u8>>,
    pub audio: Option<tokio::sync::mpsc::Sender<AudioChunk>>,
    pub audio_epoch: Arc<AtomicU64>,
    pub stop: Arc<AtomicBool>,
    pub pending: Arc<AtomicBool>,
}

/// Synchronously fetch `SCShareableContent` (displays, windows, applications).
fn fetch_shareable_content() -> Result<Retained<AnyObject>, &'static str> {
    if !CGPreflightScreenCaptureAccess() {
        let _ = CGRequestScreenCaptureAccess();
        if !CGPreflightScreenCaptureAccess() {
            return Err(DENIED);
        }
    }
    let Some(cls) = AnyClass::get(c"SCShareableContent") else {
        return Err(UNAVAILABLE);
    };
    let (tx, rx) = mpsc::sync_channel::<Result<usize, &'static str>>(1);
    let tx = Mutex::new(Some(tx));
    let block = RcBlock::new(move |content: *mut AnyObject, error: *mut NSError| {
        let res = if !error.is_null() || content.is_null() {
            Err(UNAVAILABLE)
        } else {
            unsafe {
                let _: *mut AnyObject = msg_send![content, retain];
            }
            Ok(content as usize)
        };
        if let Ok(mut g) = tx.lock() {
            if let Some(s) = g.take() {
                let _ = s.send(res);
            }
        }
    });
    unsafe {
        let _: () = msg_send![
            cls,
            getShareableContentExcludingDesktopWindows: Bool::YES,
            onScreenWindowsOnly: Bool::YES,
            completionHandler: &*block
        ];
    }
    match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(ptr)) => unsafe {
            Retained::from_raw(ptr as *mut AnyObject).ok_or(UNAVAILABLE)
        },
        Ok(Err(e)) => Err(e),
        Err(_) => Err(UNAVAILABLE),
    }
}

/// List available macOS displays first, then shareable application windows.
pub(crate) fn sources() -> Result<Vec<NativeSource>, &'static str> {
    if !CGPreflightScreenCaptureAccess() {
        let _ = CGRequestScreenCaptureAccess();
        if !CGPreflightScreenCaptureAccess() {
            return Err(DENIED);
        }
    }
    let content = fetch_shareable_content()?;
    let mut out = Vec::new();
    let main_id = CGMainDisplayID();
    let my_pid = std::process::id() as i32;

    unsafe {
        let displays: Retained<NSArray<AnyObject>> = msg_send![&*content, displays];
        for i in 0..displays.count() {
            let d = displays.objectAtIndex(i);
            let id: u32 = msg_send![&*d, displayID];
            let w: isize = msg_send![&*d, width];
            let h: isize = msg_send![&*d, height];
            if id == 0 || w < 2 || h < 2 {
                continue;
            }
            let label = if id == main_id {
                format!("Display {} (Main — {}×{})", i + 1, w, h)
            } else {
                format!("Display {} ({}×{})", i + 1, w, h)
            };
            out.push(NativeSource {
                id: SourceId::Display(u64::from(id)),
                name: label,
            });
        }

        let windows: Retained<NSArray<AnyObject>> = msg_send![&*content, windows];
        for i in 0..windows.count() {
            let w_obj = windows.objectAtIndex(i);
            let win_id: u32 = msg_send![&*w_obj, windowID];
            let layer: isize = msg_send![&*w_obj, windowLayer];
            if win_id == 0 || layer != 0 {
                continue;
            }
            let frame: objc2_core_foundation::CGRect = msg_send![&*w_obj, frame];
            if frame.size.width < 64.0 || frame.size.height < 64.0 {
                continue;
            }
            let owner: Option<Retained<AnyObject>> = msg_send![&*w_obj, owningApplication];
            let (owner_pid, owner_name) = match owner {
                Some(app) => {
                    let pid: i32 = msg_send![&*app, processID];
                    let name: Option<Retained<NSString>> = msg_send![&*app, applicationName];
                    (pid, name.map(|s| s.to_string()).unwrap_or_default())
                }
                None => (0, String::new()),
            };
            if owner_pid == my_pid || owner_name == "Window Server" || owner_name == "Dock" {
                continue;
            }
            let title: Option<Retained<NSString>> = msg_send![&*w_obj, title];
            let title_str = title.map(|s| s.to_string()).unwrap_or_default();
            let name = match (owner_name.is_empty(), title_str.is_empty()) {
                (false, false) if title_str != owner_name => format!("{owner_name} — {title_str}"),
                (false, _) => owner_name,
                (true, false) => title_str,
                (true, true) => continue,
            };
            out.push(NativeSource {
                id: SourceId::Window(u64::from(win_id)),
                name,
            });
            if out.len() >= 64 {
                break;
            }
        }
    }
    Ok(out)
}

pub(crate) fn source_size(id: SourceId) -> Result<(u32, u32), &'static str> {
    match id {
        SourceId::Display(did) => {
            let rect = CGDisplayBounds(did as u32);
            let w = (rect.size.width.round() as u32).max(2);
            let h = (rect.size.height.round() as u32).max(2);
            // Retina displays report logical points; check SCShareableContent or scale 2x if >0.
            if let Ok(content) = fetch_shareable_content() {
                unsafe {
                    let displays: Retained<NSArray<AnyObject>> = msg_send![&*content, displays];
                    for i in 0..displays.count() {
                        let d = displays.objectAtIndex(i);
                        let d_id: u32 = msg_send![&*d, displayID];
                        if u64::from(d_id) == did {
                            let dw: isize = msg_send![&*d, width];
                            let dh: isize = msg_send![&*d, height];
                            if dw >= 2 && dh >= 2 {
                                return Ok((dw as u32, dh as u32));
                            }
                        }
                    }
                }
            }
            Ok((w, h))
        }
        SourceId::Window(wid) => {
            let content = fetch_shareable_content()?;
            unsafe {
                let windows: Retained<NSArray<AnyObject>> = msg_send![&*content, windows];
                for i in 0..windows.count() {
                    let w_obj = windows.objectAtIndex(i);
                    let w_id: u32 = msg_send![&*w_obj, windowID];
                    if u64::from(w_id) == wid {
                        let frame: objc2_core_foundation::CGRect = msg_send![&*w_obj, frame];
                        let w = (frame.size.width.round() as u32).max(2);
                        let h = (frame.size.height.round() as u32).max(2);
                        return Ok((w, h));
                    }
                }
            }
            Err(NOT_FOUND)
        }
        _ => Err(NOT_FOUND),
    }
}

/// Instant one-frame still thumbnail of a display for the Go Live picker.
pub(crate) fn thumbnail(id: SourceId) -> Option<RawFrame> {
    if !CGPreflightScreenCaptureAccess() {
        return None;
    }
    let SourceId::Display(did) = id else {
        return None;
    };
    #[allow(deprecated)]
    let img = CGDisplayCreateImage(did as u32)?;
    let width = CGImageGetWidth(Some(&img));
    let height = CGImageGetHeight(Some(&img));
    let stride = CGImageGetBytesPerRow(Some(&img));
    let provider = CGImageGetDataProvider(Some(&img))?;
    let data = CGDataProviderCopyData(Some(&provider))?;
    let bytes = data.to_vec();
    if width == 0 || height == 0 || stride < width * 4 || bytes.len() < stride * height {
        return None;
    }
    Some(RawFrame {
        width: width as u32,
        height: height as u32,
        stride,
        data: bytes,
    })
}

struct DelegateIvars {
    state: Mutex<DelegateState>,
}

struct DelegateState {
    frames: SyncSender<RawFrame>,
    recycle: Receiver<Vec<u8>>,
    audio: Option<tokio::sync::mpsc::Sender<AudioChunk>>,
    audio_epoch: Arc<AtomicU64>,
    epoch: u64,
    stop: Arc<AtomicBool>,
    pending: Arc<AtomicBool>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "RustCordMacScreenStreamOutput"]
    #[ivars = DelegateIvars]
    struct StreamDelegate;

    unsafe impl NSObjectProtocol for StreamDelegate {}

    impl StreamDelegate {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn did_output_sample_buffer(
            &self,
            _stream: &AnyObject,
            sample_buffer: *mut CMSampleBuffer,
            output_type: isize,
        ) {
            if sample_buffer.is_null() {
                return;
            }
            let Ok(state) = self.ivars().state.lock() else {
                return;
            };
            if state.stop.load(Ordering::Acquire) {
                return;
            }
            // SCStreamOutputTypeScreen = 0, SCStreamOutputTypeAudio = 1
            if output_type == 0 {
                if state.pending.load(Ordering::Acquire) {
                    return;
                }
                unsafe {
                    let Some(image_buf) = CMSampleBufferGetImageBuffer(&*sample_buffer) else {
                        return;
                    };
                    let lock = CVPixelBufferLockFlags::ReadOnly;
                    if CVPixelBufferLockBaseAddress(&image_buf, lock) != kCVReturnSuccess {
                        return;
                    }
                    let width = CVPixelBufferGetWidth(&image_buf);
                    let height = CVPixelBufferGetHeight(&image_buf);
                    let stride = CVPixelBufferGetBytesPerRow(&image_buf);
                    let base = CVPixelBufferGetBaseAddress(&image_buf) as *const u8;
                    let total = stride.saturating_mul(height);

                    if width > 0 && height > 0 && stride >= width * 4 && total <= MAX_RAW_BYTES && !base.is_null() {
                        let mut buf = state.recycle.try_recv().unwrap_or_default();
                        buf.resize(total, 0);
                        ptr::copy_nonoverlapping(base, buf.as_mut_ptr(), total);
                        CVPixelBufferUnlockBaseAddress(&image_buf, lock);
                        let raw = RawFrame {
                            width: width as u32,
                            height: height as u32,
                            stride,
                            data: buf,
                        };
                        match state.frames.try_send(raw) {
                            Ok(()) => state.pending.store(true, Ordering::Release),
                            Err(TrySendError::Full(_)) => {}
                            Err(TrySendError::Disconnected(_)) => {
                                state.stop.store(true, Ordering::Release);
                            }
                        }
                    } else {
                        CVPixelBufferUnlockBaseAddress(&image_buf, lock);
                    }
                }
            } else if output_type == 1 {
                let Some(audio_tx) = &state.audio else {
                    return;
                };
                if state.audio_epoch.load(Ordering::Acquire) != state.epoch {
                    return;
                }
                if let Some(samples) = unsafe { extract_sc_audio(&*sample_buffer) } {
                    if !samples.is_empty() && samples.len() <= MAX_AUDIO_SAMPLES {
                        let _ = audio_tx.try_send(AudioChunk {
                            epoch: state.epoch,
                            samples,
                        });
                    }
                }
            }
        }

        #[unsafe(method(stream:didStopWithError:))]
        fn did_stop_with_error(&self, _stream: &AnyObject, _error: *mut NSError) {
            if let Ok(state) = self.ivars().state.lock() {
                state.stop.store(true, Ordering::Release);
            }
        }
    }
);

/// Extract 48 kHz interleaved stereo `f32` PCM from a ScreenCaptureKit audio `CMSampleBuffer`.
unsafe fn extract_sc_audio(sample: &CMSampleBuffer) -> Option<Vec<f32>> {
    use objc2_core_audio_types::{AudioBufferList, kAudioFormatFlagIsNonInterleaved};
    let desc = CMSampleBufferGetFormatDescription(sample)?;
    let asbd_ptr = CMAudioFormatDescriptionGetStreamBasicDescription(&desc);
    if asbd_ptr.is_null() {
        return None;
    }
    let asbd = &*asbd_ptr;
    let channels = asbd.mChannelsPerFrame as usize;
    let non_interleaved = (asbd.mFormatFlags & kAudioFormatFlagIsNonInterleaved) != 0;

    // Allocate space for up to 2 AudioBuffers (planar stereo L + R).
    #[repr(C)]
    struct TwoBufferList {
        num_buffers: u32,
        buffers: [objc2_core_audio_types::AudioBuffer; 2],
    }
    let mut abl = TwoBufferList {
        num_buffers: 2,
        buffers: [
            objc2_core_audio_types::AudioBuffer {
                mNumberChannels: 0,
                mDataByteSize: 0,
                mData: ptr::null_mut(),
            };
            2
        ],
    };
    let mut block_out: *mut objc2_core_media::CMBlockBuffer = ptr::null_mut();
    let rc = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        sample,
        ptr::null_mut(),
        (&raw mut abl).cast::<AudioBufferList>(),
        size_of::<TwoBufferList>(),
        None,
        None,
        0,
        &mut block_out,
    );
    let _block = NonNull::new(block_out)
        .map(|p| objc2_core_foundation::CFRetained::from_raw(p));
    if rc != 0 || abl.num_buffers == 0 {
        return None;
    }

    if non_interleaved && abl.num_buffers >= 2 {
        let left_bytes = abl.buffers[0].mDataByteSize as usize;
        let right_bytes = abl.buffers[1].mDataByteSize as usize;
        let frames = (left_bytes / 4).min(right_bytes / 4);
        if frames == 0 || abl.buffers[0].mData.is_null() || abl.buffers[1].mData.is_null() {
            return None;
        }
        let l = std::slice::from_raw_parts(abl.buffers[0].mData.cast::<f32>(), frames);
        let r = std::slice::from_raw_parts(abl.buffers[1].mData.cast::<f32>(), frames);
        let mut out = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            out.push(l[i]);
            out.push(r[i]);
        }
        Some(out)
    } else {
        let bytes = abl.buffers[0].mDataByteSize as usize;
        let count = bytes / 4;
        if count == 0 || abl.buffers[0].mData.is_null() {
            return None;
        }
        let src = std::slice::from_raw_parts(abl.buffers[0].mData.cast::<f32>(), count);
        if channels == 1 {
            let mut out = Vec::with_capacity(count * 2);
            for &s in src {
                out.push(s);
                out.push(s);
            }
            Some(out)
        } else {
            Some(src.to_vec())
        }
    }
}

pub(crate) struct Capture {
    stream: Retained<AnyObject>,
    _delegate: Retained<StreamDelegate>,
    _video_queue: DispatchRetained<DispatchQueue>,
    _audio_queue: DispatchRetained<DispatchQueue>,
    stop: Arc<AtomicBool>,
}

impl Capture {
    pub(crate) fn start(settings: Settings, outputs: Outputs) -> Result<Self, &'static str> {
        let content = fetch_shareable_content()?;
        let filter = build_content_filter(&content, settings.source)?;

        let Some(cfg_cls) = AnyClass::get(c"SCStreamConfiguration") else {
            return Err(UNAVAILABLE);
        };
        let Some(stream_cls) = AnyClass::get(c"SCStream") else {
            return Err(UNAVAILABLE);
        };

        let epoch = outputs.audio_epoch.load(Ordering::Acquire);
        let stop = outputs.stop.clone();

        unsafe {
            let cfg: Retained<AnyObject> = msg_send![cfg_cls, new];
            let _: () = msg_send![&*cfg, setWidth: settings.width as usize];
            let _: () = msg_send![&*cfg, setHeight: settings.height as usize];
            let _: () = msg_send![&*cfg, setPixelFormat: kCVPixelFormatType_32BGRA];
            let _: () = msg_send![&*cfg, setShowsCursor: Bool::new(settings.cursor)];
            let _: () = msg_send![&*cfg, setQueueDepth: 3isize];
            let interval = CMTimeMake(1, settings.fps.max(1) as i32);
            let _: () = msg_send![&*cfg, setMinimumFrameInterval: interval];

            // System/app audio capture (macOS 13+).
            let want_audio = settings.audio && outputs.audio.is_some();
            if want_audio && responds(&cfg, c"setCapturesAudio:") {
                let _: () = msg_send![&*cfg, setCapturesAudio: Bool::YES];
                if responds(&cfg, c"setExcludesCurrentProcessAudio:") {
                    let _: () = msg_send![&*cfg, setExcludesCurrentProcessAudio: Bool::YES];
                }
                if responds(&cfg, c"setSampleRate:") {
                    let _: () = msg_send![&*cfg, setSampleRate: 48_000isize];
                }
                if responds(&cfg, c"setChannelCount:") {
                    let _: () = msg_send![&*cfg, setChannelCount: 2isize];
                }
            }

            let delegate = StreamDelegate::alloc().set_ivars(DelegateIvars {
                state: Mutex::new(DelegateState {
                    frames: outputs.frames,
                    recycle: outputs.recycle,
                    audio: outputs.audio,
                    audio_epoch: outputs.audio_epoch,
                    epoch,
                    stop: outputs.stop,
                    pending: outputs.pending,
                }),
            });
            let delegate: Retained<StreamDelegate> = msg_send![super(delegate), init];

            let stream: Retained<AnyObject> = msg_send![
                msg_send![stream_cls, alloc],
                initWithFilter: &*filter,
                configuration: &*cfg,
                delegate: &*delegate
            ];

            let video_queue = DispatchQueue::new("app.rustcord.screen.video", None);
            let audio_queue = DispatchQueue::new("app.rustcord.screen.audio", None);

            let mut err: *mut NSError = ptr::null_mut();
            let added_video: Bool = msg_send![
                &*stream,
                addStreamOutput: &*delegate,
                type: 0isize,
                sampleHandlerQueue: &*video_queue,
                error: &mut err
            ];
            if !added_video.as_bool() {
                return Err(START_FAILED);
            }
            if want_audio {
                let mut audio_err: *mut NSError = ptr::null_mut();
                let _: Bool = msg_send![
                    &*stream,
                    addStreamOutput: &*delegate,
                    type: 1isize,
                    sampleHandlerQueue: &*audio_queue,
                    error: &mut audio_err
                ];
            }

            let (tx, rx) = mpsc::sync_channel::<Result<(), &'static str>>(1);
            let tx = Mutex::new(Some(tx));
            let start_block = RcBlock::new(move |error: *mut NSError| {
                let res = if error.is_null() { Ok(()) } else { Err(START_FAILED) };
                if let Ok(mut g) = tx.lock() {
                    if let Some(s) = g.take() {
                        let _ = s.send(res);
                    }
                }
            });
            let _: () = msg_send![&*stream, startCaptureWithCompletionHandler: &*start_block];
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(Ok(())) => {}
                Ok(Err(e)) => return Err(e),
                Err(_) => return Err(START_FAILED),
            }

            Ok(Self {
                stream,
                _delegate: delegate,
                _video_queue: video_queue,
                _audio_queue: audio_queue,
                stop,
            })
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let (tx, rx) = mpsc::sync_channel::<()>(1);
        let tx = Mutex::new(Some(tx));
        let stop_block = RcBlock::new(move |_error: *mut NSError| {
            if let Ok(mut g) = tx.lock() {
                if let Some(s) = g.take() {
                    let _ = s.send(());
                }
            }
        });
        unsafe {
            let _: () = msg_send![&*self.stream, stopCaptureWithCompletionHandler: &*stop_block];
        }
        let _ = rx.recv_timeout(Duration::from_secs(2));
    }
}

unsafe fn responds(obj: &AnyObject, sel_name: &std::ffi::CStr) -> bool {
    let sel = objc2::runtime::Sel::register(sel_name);
    let ok: Bool = msg_send![obj, respondsToSelector: sel];
    ok.as_bool()
}

fn build_content_filter(
    content: &AnyObject,
    source: SourceId,
) -> Result<Retained<AnyObject>, &'static str> {
    let Some(filter_cls) = AnyClass::get(c"SCContentFilter") else {
        return Err(UNAVAILABLE);
    };
    unsafe {
        match source {
            SourceId::Display(did) => {
                let displays: Retained<NSArray<AnyObject>> = msg_send![content, displays];
                for i in 0..displays.count() {
                    let d = displays.objectAtIndex(i);
                    let id: u32 = msg_send![&*d, displayID];
                    if u64::from(id) == did {
                        let empty: Retained<NSArray<AnyObject>> = NSArray::new();
                        // If specific audio apps were chosen, exclude every other app's windows/audio?
                        // For display video, exclude no windows so full display is shown.
                        let filter: Retained<AnyObject> = msg_send![
                            msg_send![filter_cls, alloc],
                            initWithDisplay: &*d,
                            excludingWindows: &*empty
                        ];
                        return Ok(filter);
                    }
                }
                Err(NOT_FOUND)
            }
            SourceId::Window(wid) => {
                let windows: Retained<NSArray<AnyObject>> = msg_send![content, windows];
                for i in 0..windows.count() {
                    let w = windows.objectAtIndex(i);
                    let id: u32 = msg_send![&*w, windowID];
                    if u64::from(id) == wid {
                        let filter: Retained<AnyObject> = msg_send![
                            msg_send![filter_cls, alloc],
                            initWithDesktopIndependentWindow: &*w
                        ];
                        return Ok(filter);
                    }
                }
                Err(NOT_FOUND)
            }
            _ => Err(NOT_FOUND),
        }
    }
}
