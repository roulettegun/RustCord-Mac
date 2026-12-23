// RustCord Mac addition; MIT OR Apache-2.0 like the rest of the crate.
//! Hardware-accelerated H.264 encoder for macOS Go Live & cameras via VideoToolbox.
//!
//! Uses `VTCompressionSession` in real-time, zero-B-frame low-latency mode with
//! dynamic bitrate updates, on-demand IDR keyframes (PLI), and Annex-B output
//! matching Discord's RTP H.264 packetizer.
#![allow(unsafe_code, unsafe_op_in_unsafe_fn)]

use objc2_core_foundation::{
    CFArrayGetCount, CFArrayGetValueAtIndex, CFBoolean, CFNumber, CFNumberType,
    CFRetained, kCFAllocatorDefault, kCFBooleanFalse,
    kCFBooleanTrue, kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks,
};
use objc2_core_media::{
    CMBlockBuffer, CMBlockBufferGetDataLength, CMBlockBufferGetDataPointer, CMFormatDescription,
    CMSampleBuffer, CMSampleBufferGetDataBuffer, CMSampleBufferGetFormatDescription,
    CMSampleBufferGetSampleAttachmentsArray, CMTime, CMTimeMake,
};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane,
    CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    kCVReturnSuccess,
};
use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::Mutex;

const UNAVAILABLE: &str = "macOS VideoToolbox hardware encoder is unavailable";
const FAILED: &str = "macOS VideoToolbox hardware encoding failed";
pub(crate) const OVERSIZED: &str = "Encoded screen frame exceeds the sharing limit";

#[derive(Clone, Copy)]
pub(crate) struct Config {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bit_rate: u32,
    pub max_bytes: usize,
    pub keyframe_interval: u32,
}

#[repr(C)]
struct OpaqueVTCompressionSession {
    _private: [u8; 0],
}
type VTCompressionSessionRef = *mut OpaqueVTCompressionSession;

type VTCompressionOutputCallback = extern "C" fn(
    output_callback_ref_con: *mut c_void,
    source_frame_ref_con: *mut c_void,
    status: i32,
    info_flags: u32,
    sample_buffer: *mut CMSampleBuffer,
);

const K_CM_VIDEO_CODEC_TYPE_H264: u32 = u32::from_be_bytes(*b"avc1");

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    fn VTCompressionSessionCreate(
        allocator: *const c_void,
        width: i32,
        height: i32,
        codec_type: u32,
        encoder_specification: *const c_void,
        source_image_buffer_attributes: *const c_void,
        compressed_data_allocator: *const c_void,
        output_callback: Option<VTCompressionOutputCallback>,
        output_callback_ref_con: *mut c_void,
        compression_session_out: *mut VTCompressionSessionRef,
    ) -> i32;
    fn VTCompressionSessionPrepareToEncodeFrames(session: VTCompressionSessionRef) -> i32;
    fn VTCompressionSessionEncodeFrame(
        session: VTCompressionSessionRef,
        image_buffer: *const c_void,
        presentation_timestamp: CMTime,
        duration: CMTime,
        frame_properties: *const c_void,
        source_frame_ref_con: *mut c_void,
        info_flags_out: *mut u32,
    ) -> i32;
    fn VTCompressionSessionCompleteFrames(
        session: VTCompressionSessionRef,
        complete_until_pts: CMTime,
    ) -> i32;
    fn VTCompressionSessionInvalidate(session: VTCompressionSessionRef);
    fn VTSessionSetProperty(
        session: *mut c_void,
        property_key: *const c_void,
        property_value: *const c_void,
    ) -> i32;

    static kVTCompressionPropertyKey_RealTime: *const c_void;
    static kVTCompressionPropertyKey_ProfileLevel: *const c_void;
    static kVTCompressionPropertyKey_AllowFrameReordering: *const c_void;
    static kVTCompressionPropertyKey_AverageBitRate: *const c_void;
    static kVTCompressionPropertyKey_ExpectedFrameRate: *const c_void;
    static kVTCompressionPropertyKey_MaxKeyFrameInterval: *const c_void;
    static kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration: *const c_void;
    static kVTEncodeFrameOptionKey_ForceKeyFrame: *const c_void;
    static kVTProfileLevel_H264_Main_AutoLevel: *const c_void;
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
        video_desc: *const CMFormatDescription,
        parameter_set_index: usize,
        parameter_set_pointer_out: *mut *const u8,
        parameter_set_size_out: *mut usize,
        parameter_set_count_out: *mut usize,
        nal_unit_header_length_out: *mut i32,
    ) -> i32;
    static kCMSampleAttachmentKey_NotSync: *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *const c_void;
    fn CFDictionaryGetValue(
        the_dict: *const c_void,
        key: *const c_void,
    ) -> *const c_void;
    fn CFBooleanGetValue(boolean: *const c_void) -> bool;
}

struct EncodedSlot {
    result: Mutex<Option<Result<(Vec<u8>, bool), &'static str>>>,
    max_bytes: usize,
}

extern "C" fn output_callback(
    output_callback_ref_con: *mut c_void,
    _source_frame_ref_con: *mut c_void,
    status: i32,
    _info_flags: u32,
    sample_buffer: *mut CMSampleBuffer,
) {
    if output_callback_ref_con.is_null() {
        return;
    }
    let slot = unsafe { &*(output_callback_ref_con as *const EncodedSlot) };
    let outcome = if status != 0 || sample_buffer.is_null() {
        Err(FAILED)
    } else {
        unsafe { extract_annex_b(&*sample_buffer, slot.max_bytes) }
    };
    if let Ok(mut guard) = slot.result.lock() {
        *guard = Some(outcome);
    }
}

unsafe fn extract_annex_b(
    sample: &CMSampleBuffer,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), &'static str> {
    let mut is_keyframe = true;
    if let Some(attachments) = CMSampleBufferGetSampleAttachmentsArray(sample, false) {
        if CFArrayGetCount(&attachments) > 0 {
            let dict = CFArrayGetValueAtIndex(&attachments, 0);
            if !dict.is_null() {
                let not_sync = CFDictionaryGetValue(dict, kCMSampleAttachmentKey_NotSync);
                if !not_sync.is_null() && CFBooleanGetValue(not_sync) {
                    is_keyframe = false;
                }
            }
        }
    }

    let mut out = Vec::with_capacity(32 * 1024);
    let mut nal_header_len = 4usize;

    if let Some(desc) = CMSampleBufferGetFormatDescription(sample) {
        let mut param_count = 0usize;
        let mut hdr_len = 4i32;
        let rc = CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
            &*desc,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut param_count,
            &mut hdr_len,
        );
        if rc == 0 && hdr_len > 0 && hdr_len <= 4 {
            nal_header_len = hdr_len as usize;
        }
        if is_keyframe && rc == 0 {
            for i in 0..param_count {
                let mut ptr_out: *const u8 = ptr::null();
                let mut size_out = 0usize;
                if CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                    &*desc,
                    i,
                    &mut ptr_out,
                    &mut size_out,
                    ptr::null_mut(),
                    ptr::null_mut(),
                ) == 0
                    && !ptr_out.is_null()
                    && size_out > 0
                {
                    if out.len() + 4 + size_out > max_bytes {
                        return Err(OVERSIZED);
                    }
                    out.extend_from_slice(&[0, 0, 0, 1]);
                    out.extend_from_slice(std::slice::from_raw_parts(ptr_out, size_out));
                }
            }
        }
    }

    let Some(block) = CMSampleBufferGetDataBuffer(sample) else {
        return Ok((Vec::new(), false));
    };
    let total_len = CMBlockBufferGetDataLength(&block);
    if total_len == 0 {
        return Ok((Vec::new(), false));
    }

    let mut data_ptr: *mut i8 = ptr::null_mut();
    let mut length_at_offset = 0usize;
    let status = CMBlockBufferGetDataPointer(
        &block,
        0,
        &mut length_at_offset,
        ptr::null_mut(),
        &mut data_ptr,
    );
    let contiguous: Vec<u8>;
    let bytes: &[u8] = if status == 0 && !data_ptr.is_null() && length_at_offset >= total_len {
        std::slice::from_raw_parts(data_ptr.cast::<u8>(), total_len)
    } else {
        contiguous = copy_block_bytes(&block, total_len)?;
        &contiguous
    };

    let mut offset = 0usize;
    while offset + nal_header_len <= bytes.len() {
        let mut nal_len = 0usize;
        for b in &bytes[offset..offset + nal_header_len] {
            nal_len = (nal_len << 8) | usize::from(*b);
        }
        offset += nal_header_len;
        if nal_len == 0 || offset + nal_len > bytes.len() {
            break;
        }
        if out.len() + 4 + nal_len > max_bytes {
            return Err(OVERSIZED);
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&bytes[offset..offset + nal_len]);
        offset += nal_len;
    }

    Ok((out, is_keyframe))
}

unsafe fn copy_block_bytes(block: &CMBlockBuffer, len: usize) -> Result<Vec<u8>, &'static str> {
    let mut buf = vec![0u8; len];
    let Some(dst) = NonNull::new(buf.as_mut_ptr().cast()) else {
        return Err(FAILED);
    };
    let rc = objc2_core_media::CMBlockBufferCopyDataBytes(block, 0, len, dst);
    if rc != 0 {
        return Err(FAILED);
    }
    Ok(buf)
}

pub(crate) struct Encoder {
    session: VTCompressionSessionRef,
    slot: *mut EncodedSlot,
    width: u32,
    height: u32,
    fps: u32,
    frame_index: i64,
    nv12_buf: Vec<u8>,
}

// SAFETY: `Encoder` lives exclusively on the single `rustcord-screen` worker thread.
unsafe impl Send for Encoder {}

impl Encoder {
    pub(crate) fn new(config: Config) -> Result<Self, &'static str> {
        let slot = Box::into_raw(Box::new(EncodedSlot {
            result: Mutex::new(None),
            max_bytes: config.max_bytes,
        }));
        let mut session: VTCompressionSessionRef = ptr::null_mut();
        let status = unsafe {
            VTCompressionSessionCreate(
                ptr::null(),
                config.width as i32,
                config.height as i32,
                K_CM_VIDEO_CODEC_TYPE_H264,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                Some(output_callback),
                slot.cast(),
                &mut session,
            )
        };
        if status != 0 || session.is_null() {
            unsafe { drop(Box::from_raw(slot)) };
            return Err(UNAVAILABLE);
        }

        let mut enc = Self {
            session,
            slot,
            width: config.width,
            height: config.height,
            fps: config.fps.max(1),
            frame_index: 0,
            nv12_buf: vec![0u8; config.width as usize * config.height as usize * 3 / 2],
        };

        unsafe {
            let s = enc.session.cast::<c_void>();
            let true_ref = kCFBooleanTrue.map(|b| b as *const CFBoolean as *const c_void).unwrap_or(ptr::null());
            let false_ref = kCFBooleanFalse.map(|b| b as *const CFBoolean as *const c_void).unwrap_or(ptr::null());
            let _ = VTSessionSetProperty(s, kVTCompressionPropertyKey_RealTime, true_ref);
            let _ = VTSessionSetProperty(s, kVTCompressionPropertyKey_AllowFrameReordering, false_ref);
            let _ = VTSessionSetProperty(
                s,
                kVTCompressionPropertyKey_ProfileLevel,
                kVTProfileLevel_H264_Main_AutoLevel,
            );
            set_i32_prop(s, kVTCompressionPropertyKey_ExpectedFrameRate, config.fps as i32);
            set_i32_prop(
                s,
                kVTCompressionPropertyKey_MaxKeyFrameInterval,
                config.keyframe_interval.max(1) as i32,
            );
            set_i32_prop(
                s,
                kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration,
                (config.keyframe_interval / config.fps.max(1)).max(1) as i32,
            );
        }
        let _ = enc.set_bitrate(config.bit_rate);
        if unsafe { VTCompressionSessionPrepareToEncodeFrames(enc.session) } != 0 {
            return Err(UNAVAILABLE);
        }
        Ok(enc)
    }

    pub(crate) fn set_bitrate(&mut self, bitrate: u32) -> Result<(), &'static str> {
        let rc = unsafe {
            set_i32_prop(
                self.session.cast(),
                kVTCompressionPropertyKey_AverageBitRate,
                bitrate.clamp(150_000, 25_000_000) as i32,
            )
        };
        if rc == 0 { Ok(()) } else { Err(FAILED) }
    }

    pub(crate) fn encode_with(
        &mut self,
        size: usize,
        force_keyframe: bool,
        fill: impl FnOnce(&mut [u8]) -> Result<(), &'static str>,
    ) -> Result<(Vec<u8>, bool), &'static str> {
        let expected = self.width as usize * self.height as usize * 3 / 2;
        if size != expected {
            return Err(FAILED);
        }
        self.nv12_buf.resize(expected, 0);
        fill(&mut self.nv12_buf)?;

        unsafe {
            let mut pb_ptr: *mut CVPixelBuffer = ptr::null_mut();
            let rc = CVPixelBufferCreate(
                kCFAllocatorDefault,
                self.width as usize,
                self.height as usize,
                kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                None,
                NonNull::new_unchecked(&mut pb_ptr),
            );
            if rc != kCVReturnSuccess || pb_ptr.is_null() {
                return Err(FAILED);
            }
            let pb = CFRetained::from_raw(NonNull::new_unchecked(pb_ptr));
            if CVPixelBufferLockBaseAddress(&pb, CVPixelBufferLockFlags(0)) != kCVReturnSuccess {
                return Err(FAILED);
            }
            let w = self.width as usize;
            let h = self.height as usize;
            let y_base = CVPixelBufferGetBaseAddressOfPlane(&pb, 0).cast::<u8>();
            let y_stride = CVPixelBufferGetBytesPerRowOfPlane(&pb, 0);
            let uv_base = CVPixelBufferGetBaseAddressOfPlane(&pb, 1).cast::<u8>();
            let uv_stride = CVPixelBufferGetBytesPerRowOfPlane(&pb, 1);
            if y_base.is_null() || uv_base.is_null() || y_stride < w || uv_stride < w {
                CVPixelBufferUnlockBaseAddress(&pb, CVPixelBufferLockFlags(0));
                return Err(FAILED);
            }
            for row in 0..h {
                ptr::copy_nonoverlapping(
                    self.nv12_buf[row * w..].as_ptr(),
                    y_base.add(row * y_stride),
                    w,
                );
            }
            let uv_src = &self.nv12_buf[w * h..];
            for row in 0..(h / 2) {
                ptr::copy_nonoverlapping(
                    uv_src[row * w..].as_ptr(),
                    uv_base.add(row * uv_stride),
                    w,
                );
            }
            CVPixelBufferUnlockBaseAddress(&pb, CVPixelBufferLockFlags(0));

            if let Ok(mut guard) = (*self.slot).result.lock() {
                *guard = None;
            }

            let frame_props = if force_keyframe {
                let key = kVTEncodeFrameOptionKey_ForceKeyFrame;
                let val = kCFBooleanTrue
                    .map(|b| b as *const CFBoolean as *const c_void)
                    .unwrap_or(ptr::null());
                CFDictionaryCreate(
                    ptr::null(),
                    &key,
                    &val,
                    1,
                    (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
                    (&raw const kCFTypeDictionaryValueCallBacks).cast(),
                )
            } else {
                ptr::null()
            };

            let pts = CMTimeMake(self.frame_index, self.fps as i32);
            let dur = CMTimeMake(1, self.fps as i32);
            self.frame_index += 1;

            let mut flags = 0u32;
            let encode_rc = VTCompressionSessionEncodeFrame(
                self.session,
                CFRetained::as_ptr(&pb).as_ptr().cast(),
                pts,
                dur,
                frame_props,
                ptr::null_mut(),
                &mut flags,
            );
            if !frame_props.is_null() {
                CFRelease(frame_props);
            }
            if encode_rc != 0 {
                return Err(FAILED);
            }
            let _ = VTCompressionSessionCompleteFrames(self.session, pts);

            let outcome = (*self.slot)
                .result
                .lock()
                .ok()
                .and_then(|mut g| g.take())
                .unwrap_or(Ok((Vec::new(), false)));
            outcome
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            VTCompressionSessionInvalidate(self.session);
            CFRelease(self.session.cast());
            drop(Box::from_raw(self.slot));
        }
    }
}

unsafe fn set_i32_prop(session: *mut c_void, key: *const c_void, value: i32) -> i32 {
    let Some(num) = CFNumber::new(kCFAllocatorDefault, CFNumberType::SInt32Type, (&raw const value).cast()) else {
        return -1;
    };
    VTSessionSetProperty(session, key, CFRetained::as_ptr(&num).as_ptr().cast())
}
