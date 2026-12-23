// RustCord Mac addition; MIT OR Apache-2.0 like the rest of the crate.
//! Hardware-accelerated H.264 decoder for watched Go Live streams & remote cameras on
//! macOS via VideoToolbox (`VTDecompressionSession`).
//!
//! Parses Annex-B access units from Discord's WebRTC stream, extracts SPS/PPS parameter
//! sets to build a `CMVideoFormatDescription`, converts slice NALs to AVCC length-prefixed
//! `CMSampleBuffer`s, and decodes synchronously into NV12 (`CVPixelBuffer`) planes.
#![allow(unsafe_code, unsafe_op_in_unsafe_fn)]

use crate::video_rgba::{Chroma, Planes};
use objc2_core_foundation::{
    CFNumber, CFNumberType, CFRetained, kCFAllocatorDefault, kCFBooleanTrue,
    kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks,
};
use objc2_core_media::{
    CMBlockBuffer, CMBlockBufferCreateWithMemoryBlock, CMFormatDescription, CMSampleBuffer,
    CMSampleBufferCreateReady,
};
use objc2_core_video::{
    CVImageBuffer, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelBufferPixelFormatTypeKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, kCVReturnSuccess,
};
use std::ffi::c_void;
use std::ptr::{self, NonNull};

const FAILED: &str = "macOS VideoToolbox H.264 decoding failed";

#[repr(C)]
struct OpaqueVTDecompressionSession {
    _private: [u8; 0],
}
type VTDecompressionSessionRef = *mut OpaqueVTDecompressionSession;

type VTDecompressionOutputCallback = extern "C" fn(
    decompression_output_ref_con: *mut c_void,
    source_frame_ref_con: *mut c_void,
    status: i32,
    info_flags: u32,
    image_buffer: *mut CVImageBuffer,
    pts: objc2_core_media::CMTime,
    duration: objc2_core_media::CMTime,
);

#[repr(C)]
struct VTDecompressionOutputCallbackRecord {
    decompression_output_callback: Option<VTDecompressionOutputCallback>,
    decompression_output_ref_con: *mut c_void,
}

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    fn VTDecompressionSessionCreate(
        allocator: *const c_void,
        video_format_description: *const CMFormatDescription,
        video_decoder_specification: *const c_void,
        destination_image_buffer_attributes: *const c_void,
        output_callback: *const VTDecompressionOutputCallbackRecord,
        decompression_session_out: *mut VTDecompressionSessionRef,
    ) -> i32;
    fn VTDecompressionSessionDecodeFrame(
        session: VTDecompressionSessionRef,
        sample_buffer: *const CMSampleBuffer,
        decode_flags: u32,
        source_frame_ref_con: *mut c_void,
        info_flags_out: *mut u32,
    ) -> i32;
    fn VTDecompressionSessionWaitForAsynchronousFrames(
        session: VTDecompressionSessionRef,
    ) -> i32;
    fn VTDecompressionSessionInvalidate(session: VTDecompressionSessionRef);
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMVideoFormatDescriptionCreateFromH264ParameterSets(
        allocator: *const c_void,
        parameter_set_count: usize,
        parameter_set_pointers: *const *const u8,
        parameter_set_sizes: *const usize,
        nal_unit_header_length: i32,
        format_description_out: *mut *const CMFormatDescription,
    ) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRetain(cf: *const c_void) -> *const c_void;
    fn CFRelease(cf: *const c_void);
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *const c_void;
}

struct FrameOut {
    buffer: *mut CVImageBuffer,
    status: i32,
}

extern "C" fn decode_callback(
    _ref_con: *mut c_void,
    source_frame_ref_con: *mut c_void,
    status: i32,
    _info_flags: u32,
    image_buffer: *mut CVImageBuffer,
    _pts: objc2_core_media::CMTime,
    _duration: objc2_core_media::CMTime,
) {
    if source_frame_ref_con.is_null() {
        return;
    }
    unsafe {
        let out = &mut *(source_frame_ref_con as *mut FrameOut);
        out.status = status;
        if status == 0 && !image_buffer.is_null() {
            CFRetain(image_buffer.cast());
            out.buffer = image_buffer;
        }
    }
}

pub(crate) struct Decoder {
    session: Option<VTDecompressionSessionRef>,
    format_desc: Option<*const CMFormatDescription>,
    sps: Vec<u8>,
    pps: Vec<u8>,
    avcc_buf: Vec<u8>,
    hardware: bool,
}

// SAFETY: `Decoder` lives exclusively on one sender's decoding thread.
unsafe impl Send for Decoder {}

impl Decoder {
    pub(crate) fn new(hardware: bool) -> Result<Self, &'static str> {
        Ok(Self {
            session: None,
            format_desc: None,
            sps: Vec::new(),
            pps: Vec::new(),
            avcc_buf: Vec::new(),
            hardware,
        })
    }

    pub(crate) fn hardware_output(&self) -> bool {
        self.hardware && self.session.is_some()
    }

    fn reset_session(&mut self) {
        if let Some(session) = self.session.take() {
            unsafe {
                VTDecompressionSessionInvalidate(session);
                CFRelease(session.cast());
            }
        }
        if let Some(desc) = self.format_desc.take() {
            unsafe { CFRelease(desc.cast()) };
        }
    }

    fn ensure_session(&mut self) -> Result<(), &'static str> {
        if self.session.is_some() {
            return Ok(());
        }
        if self.sps.is_empty() || self.pps.is_empty() {
            return Ok(());
        }
        unsafe {
            let ptrs = [self.sps.as_ptr(), self.pps.as_ptr()];
            let sizes = [self.sps.len(), self.pps.len()];
            let mut desc: *const CMFormatDescription = ptr::null();
            let rc = CMVideoFormatDescriptionCreateFromH264ParameterSets(
                ptr::null(),
                2,
                ptrs.as_ptr(),
                sizes.as_ptr(),
                4,
                &mut desc,
            );
            if rc != 0 || desc.is_null() {
                return Err(FAILED);
            }
            let pix_fmt = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange as i32;
            let Some(num) = CFNumber::new(
                kCFAllocatorDefault,
                CFNumberType::SInt32Type,
                (&raw const pix_fmt).cast(),
            ) else {
                CFRelease(desc.cast());
                return Err(FAILED);
            };
            let key: *const c_void = kCVPixelBufferPixelFormatTypeKey as *const _ as *const c_void;
            let val: *const c_void = CFRetained::as_ptr(&num).as_ptr().cast();
            let dest_attrs = CFDictionaryCreate(
                ptr::null(),
                &key,
                &val,
                1,
                (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
                (&raw const kCFTypeDictionaryValueCallBacks).cast(),
            );
            let cb = VTDecompressionOutputCallbackRecord {
                decompression_output_callback: Some(decode_callback),
                decompression_output_ref_con: ptr::null_mut(),
            };
            let mut session: VTDecompressionSessionRef = ptr::null_mut();
            let create_rc = VTDecompressionSessionCreate(
                ptr::null(),
                desc,
                ptr::null(),
                dest_attrs,
                &cb,
                &mut session,
            );
            if !dest_attrs.is_null() {
                CFRelease(dest_attrs);
            }
            if create_rc != 0 || session.is_null() {
                CFRelease(desc.cast());
                return Err(FAILED);
            }
            let _ = kCFBooleanTrue;
            self.format_desc = Some(desc);
            self.session = Some(session);
            Ok(())
        }
    }

    pub(crate) fn decode(
        &mut self,
        data: &[u8],
        _keyframe: bool,
        deliver: &mut dyn FnMut(&Planes<'_>) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let mut params_changed = false;
        self.avcc_buf.clear();

        for nal in split_annex_b(data) {
            if nal.is_empty() {
                continue;
            }
            let nal_type = nal[0] & 0x1f;
            match nal_type {
                7 => {
                    if self.sps.as_slice() != nal {
                        self.sps.clear();
                        self.sps.extend_from_slice(nal);
                        params_changed = true;
                    }
                }
                8 => {
                    if self.pps.as_slice() != nal {
                        self.pps.clear();
                        self.pps.extend_from_slice(nal);
                        params_changed = true;
                    }
                }
                6 | 9 => {} // SEI / AUD skipped
                _ => {
                    let len = u32::try_from(nal.len()).map_err(|_| FAILED)?;
                    self.avcc_buf.extend_from_slice(&len.to_be_bytes());
                    self.avcc_buf.extend_from_slice(nal);
                }
            }
        }

        if params_changed {
            self.reset_session();
        }
        if self.avcc_buf.is_empty() {
            return Ok(());
        }
        self.ensure_session()?;
        let (Some(session), Some(desc)) = (self.session, self.format_desc) else {
            return Ok(());
        };

        unsafe {
            let mut block_ptr: *mut CMBlockBuffer = ptr::null_mut();
            let block_rc = CMBlockBufferCreateWithMemoryBlock(
                kCFAllocatorDefault,
                self.avcc_buf.as_mut_ptr().cast(),
                self.avcc_buf.len(),
                objc2_core_foundation::kCFAllocatorNull,
                ptr::null(),
                0,
                self.avcc_buf.len(),
                0,
                NonNull::new_unchecked(&mut block_ptr),
            );
            if block_rc != 0 || block_ptr.is_null() {
                return Err(FAILED);
            }
            let block = CFRetained::from_raw(NonNull::new_unchecked(block_ptr));

            let sample_size = self.avcc_buf.len();
            let mut sample_ptr: *mut CMSampleBuffer = ptr::null_mut();
            let sample_rc = CMSampleBufferCreateReady(
                kCFAllocatorDefault,
                Some(&block),
                Some(&*desc),
                1,
                0,
                ptr::null(),
                1,
                &sample_size,
                NonNull::new_unchecked(&mut sample_ptr),
            );
            if sample_rc != 0 || sample_ptr.is_null() {
                return Err(FAILED);
            }
            let sample = CFRetained::from_raw(NonNull::new_unchecked(sample_ptr));

            let mut out = FrameOut {
                buffer: ptr::null_mut(),
                status: 0,
            };
            let mut info_flags = 0u32;
            // Synchronous decode (decode_flags = 0): callback runs before DecodeFrame returns.
            let dec_rc = VTDecompressionSessionDecodeFrame(
                session,
                CFRetained::as_ptr(&sample).as_ptr(),
                0,
                (&raw mut out).cast(),
                &mut info_flags,
            );
            let _ = VTDecompressionSessionWaitForAsynchronousFrames(session);
            if dec_rc != 0 || out.status != 0 {
                if !out.buffer.is_null() {
                    CFRelease(out.buffer.cast());
                }
                return Err(FAILED);
            }
            if out.buffer.is_null() {
                return Ok(());
            }
            let pb = CFRetained::from_raw(NonNull::new_unchecked(out.buffer));
            let lock = CVPixelBufferLockFlags::ReadOnly;
            if CVPixelBufferLockBaseAddress(&pb, lock) != kCVReturnSuccess {
                return Err(FAILED);
            }
            let width = CVPixelBufferGetWidth(&pb);
            let height = CVPixelBufferGetHeight(&pb);
            let y_base = CVPixelBufferGetBaseAddressOfPlane(&pb, 0).cast::<u8>();
            let y_stride = CVPixelBufferGetBytesPerRowOfPlane(&pb, 0);
            let uv_base = CVPixelBufferGetBaseAddressOfPlane(&pb, 1).cast::<u8>();
            let uv_stride = CVPixelBufferGetBytesPerRowOfPlane(&pb, 1);

            let res = if width > 0
                && height > 0
                && !y_base.is_null()
                && !uv_base.is_null()
                && y_stride >= width
                && uv_stride >= width
            {
                let y = std::slice::from_raw_parts(y_base, y_stride * height);
                let uv = std::slice::from_raw_parts(uv_base, uv_stride * height.div_ceil(2));
                let planes = Planes {
                    width,
                    height,
                    y,
                    y_stride,
                    chroma: Chroma::Interleaved { uv, stride: uv_stride },
                };
                deliver(&planes)
            } else {
                Ok(())
            };
            CVPixelBufferUnlockBaseAddress(&pb, lock);
            res
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        self.reset_session();
    }
}

/// Split an Annex-B byte stream (3-byte or 4-byte start codes) into individual NAL slices.
fn split_annex_b(data: &[u8]) -> Vec<&[u8]> {
    let mut nals = Vec::new();
    let mut i = 0usize;
    let mut start: Option<usize> = None;
    while i + 2 < data.len() {
        let code_len = if i + 3 < data.len()
            && data[i] == 0
            && data[i + 1] == 0
            && data[i + 2] == 0
            && data[i + 3] == 1
        {
            4
        } else if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            3
        } else {
            0
        };
        if code_len > 0 {
            if let Some(s) = start {
                if s < i {
                    nals.push(&data[s..i]);
                }
            }
            i += code_len;
            start = Some(i);
        } else {
            i += 1;
        }
    }
    if let Some(s) = start {
        if s < data.len() {
            nals.push(&data[s..]);
        }
    }
    nals
}
