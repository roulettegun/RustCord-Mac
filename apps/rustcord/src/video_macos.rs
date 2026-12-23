//! Native macOS video and audio decoding via AVFoundation (`AVAssetReader`) +
//! CoreMedia + CoreVideo (hardware-accelerated VideoToolbox under the hood).
//!
//! Feeds RustCord Mac's GIFV/MP4 clips (`video.rs`), video attachment thumbnails
//! (`expression.rs`), inline video player with seeking & synced sound
//! (`video_player.rs`), and video quests (`quest_video.rs`).

use crate::video::{FrameRows, MediaSrc};
use eframe::egui::ColorImage;
use objc2::{rc::Retained, runtime::AnyObject};
use objc2_av_foundation::{
    AVAsset, AVAssetReader, AVAssetReaderOutput, AVAssetReaderTrackOutput, AVAssetTrack,
    AVMediaTypeAudio, AVMediaTypeVideo, AVURLAsset,
};
use objc2_core_audio_types::kAudioFormatLinearPCM;
use objc2_core_media::{
    CMAudioFormatDescriptionGetStreamBasicDescription, CMBlockBufferCopyDataBytes,
    CMBlockBufferGetDataLength, CMSampleBufferGetDataBuffer, CMSampleBufferGetFormatDescription,
    CMSampleBufferGetImageBuffer, CMSampleBufferGetPresentationTimeStamp, CMTime,
    CMTimeGetSeconds, CMTimeMake, CMTimeRange, kCMTimePositiveInfinity,
};
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA,
    kCVReturnSuccess,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Temporary file holding in-memory clip bytes for `AVURLAsset`, removed on drop.
struct TempMediaFile {
    path: PathBuf,
}

impl TempMediaFile {
    fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("rustcord-mac-media-{pid}-{id}.mp4"));
        std::fs::write(&path, bytes).map_err(|e| format!("temp media write failed: {e}"))?;
        Ok(Self { path })
    }
}

impl Drop for TempMediaFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn open_local_asset(src: MediaSrc<'_>) -> Result<(Retained<AVURLAsset>, Option<TempMediaFile>), String> {
    let (path_str, temp) = match src {
        MediaSrc::Bytes(bytes) => {
            let tmp = TempMediaFile::from_bytes(bytes)?;
            let s = tmp.path.to_string_lossy().into_owned();
            (s, Some(tmp))
        }
        MediaSrc::Url(url) => {
            if url.starts_with("http://") || url.starts_with("https://") {
                // `AVAssetReader` requires a file-based asset; returning an error lets
                // `video_player.rs` download once to its cache file for instant seeking.
                return Err("download required for AVAssetReader".into());
            }
            let stripped = url.strip_prefix("file://").unwrap_or(url);
            (stripped.to_string(), None)
        }
    };
    let ns_path = NSString::from_str(&path_str);
    let ns_url = NSURL::fileURLWithPath(&ns_path);
    let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&ns_url, None) };
    Ok((asset, temp))
}

fn cmtime_to_100ns(t: CMTime) -> i64 {
    let secs = unsafe { CMTimeGetSeconds(t) };
    if secs.is_finite() && secs >= 0.0 {
        (secs * 10_000_000.0) as i64
    } else {
        0
    }
}

fn build_video_reader(
    asset: &AVAsset,
    track: &AVAssetTrack,
    start_100ns: Option<i64>,
) -> Result<(Retained<AVAssetReader>, Retained<AVAssetReaderTrackOutput>), String> {
    unsafe {
        let reader = AVAssetReader::assetReaderWithAsset_error(asset)
            .map_err(|e| format!("AVAssetReader init failed: {e:?}"))?;
        if let Some(pos) = start_100ns {
            let start = CMTimeMake(pos.max(0), 10_000_000);
            reader.setTimeRange(CMTimeRange {
                start,
                duration: kCMTimePositiveInfinity,
            });
        }
        let key: &NSString = &*(kCVPixelBufferPixelFormatTypeKey as *const _ as *const NSString);
        let val = NSNumber::numberWithUnsignedInt(kCVPixelFormatType_32BGRA);
        let val_obj: &AnyObject = &*Retained::as_ptr(&val).cast::<AnyObject>();
        let settings = NSDictionary::from_slices(&[key], &[val_obj]);
        let output = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(
            track,
            Some(&settings),
        );
        output.setAlwaysCopiesSampleData(false);
        let output_base: &AVAssetReaderOutput = &output;
        if !reader.canAddOutput(output_base) {
            return Err("AVAssetReader cannot attach video track output".into());
        }
        reader.addOutput(output_base);
        if !reader.startReading() {
            let detail = reader
                .error()
                .map(|e| format!("{e:?}"))
                .unwrap_or_else(|| "unknown error".into());
            return Err(format!("AVAssetReader failed to start: {detail}"));
        }
        Ok((reader, output))
    }
}

/// Decode video frames from `src` using macOS AVFoundation (`AVAssetReader`),
/// supporting seeking, duration reporting, and zero-copy BGRA→RGBA row reads.
pub fn mac_read_frames(
    src: MediaSrc<'_>,
    scale: &dyn Fn(&FrameRows) -> ColorImage,
    seek: &mut dyn FnMut() -> Option<i64>,
    on_duration: &mut dyn FnMut(i64),
    on_frame: &mut dyn FnMut(i64, ColorImage) -> bool,
) -> Result<(), String> {
    let (url_asset, _temp) = open_local_asset(src)?;
    let asset: &AVAsset = &url_asset;
    unsafe {
        let dur_secs = CMTimeGetSeconds(asset.duration());
        if dur_secs.is_finite() && dur_secs > 0.0 {
            on_duration((dur_secs * 10_000_000.0) as i64);
        }
        let video_type = AVMediaTypeVideo.ok_or_else(|| "AVMediaTypeVideo unavailable".to_string())?;
        #[allow(deprecated)]
        let tracks = asset.tracksWithMediaType(video_type);
        let track = tracks
            .iter()
            .find(|t| t.isEnabled())
            .or_else(|| tracks.firstObject())
            .ok_or_else(|| "no video track".to_string())?;

        let initial_seek = seek();
        let (mut reader, mut output) = build_video_reader(asset, &track, initial_seek)?;

        loop {
            if let Some(pos) = seek() {
                reader.cancelReading();
                let (next_reader, next_output) = build_video_reader(asset, &track, Some(pos))?;
                reader = next_reader;
                output = next_output;
            }
            let Some(sample) = output.copyNextSampleBuffer() else {
                break;
            };
            let ts = cmtime_to_100ns(CMSampleBufferGetPresentationTimeStamp(&sample));
            let Some(image_buf) = CMSampleBufferGetImageBuffer(&sample) else {
                continue;
            };
            let lock_flags = CVPixelBufferLockFlags::ReadOnly;
            if CVPixelBufferLockBaseAddress(&image_buf, lock_flags) != kCVReturnSuccess {
                continue;
            }
            let width = CVPixelBufferGetWidth(&image_buf);
            let height = CVPixelBufferGetHeight(&image_buf);
            let stride = CVPixelBufferGetBytesPerRow(&image_buf);
            let base = CVPixelBufferGetBaseAddress(&image_buf) as *const u8;

            let img = if width > 0 && height > 0 && stride >= width * 4 && !base.is_null() {
                let bytes = std::slice::from_raw_parts(base, stride * height);
                let row_fn = |y: usize, out: &mut [u8]| {
                    let src_row = &bytes[y * stride..y * stride + width * 4];
                    for (dst_px, src_px) in out.chunks_exact_mut(4).zip(src_row.chunks_exact(4)) {
                        // kCVPixelFormatType_32BGRA -> RGBA
                        dst_px[0] = src_px[2];
                        dst_px[1] = src_px[1];
                        dst_px[2] = src_px[0];
                        dst_px[3] = 255;
                    }
                };
                let rows = FrameRows {
                    size: [width, height],
                    row: &row_fn,
                };
                Some(scale(&rows))
            } else {
                None
            };
            CVPixelBufferUnlockBaseAddress(&image_buf, lock_flags);

            if let Some(img) = img {
                if !on_frame(ts, img) {
                    reader.cancelReading();
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

fn build_audio_reader(
    asset: &AVAsset,
    track: &AVAssetTrack,
    start_100ns: Option<i64>,
) -> Result<(Retained<AVAssetReader>, Retained<AVAssetReaderTrackOutput>), String> {
    unsafe {
        let reader = AVAssetReader::assetReaderWithAsset_error(asset)
            .map_err(|e| format!("AVAssetReader audio init failed: {e:?}"))?;
        if let Some(pos) = start_100ns {
            let start = CMTimeMake(pos.max(0), 10_000_000);
            reader.setTimeRange(CMTimeRange {
                start,
                duration: kCMTimePositiveInfinity,
            });
        }
        let k_fmt = NSString::from_str("AVFormatIDKey");
        let k_bits = NSString::from_str("AVLinearPCMBitDepthKey");
        let k_float = NSString::from_str("AVLinearPCMIsFloatKey");
        let k_big = NSString::from_str("AVLinearPCMIsBigEndianKey");
        let k_non_interleaved = NSString::from_str("AVLinearPCMIsNonInterleaved");

        let v_fmt = NSNumber::numberWithUnsignedInt(kAudioFormatLinearPCM);
        let v_bits = NSNumber::numberWithInt(32);
        let v_true = NSNumber::numberWithBool(true);
        let v_false = NSNumber::numberWithBool(false);

        let keys: [&NSString; 5] = [&k_fmt, &k_bits, &k_float, &k_big, &k_non_interleaved];
        let vals: [&AnyObject; 5] = [
            &*Retained::as_ptr(&v_fmt).cast::<AnyObject>(),
            &*Retained::as_ptr(&v_bits).cast::<AnyObject>(),
            &*Retained::as_ptr(&v_true).cast::<AnyObject>(),
            &*Retained::as_ptr(&v_false).cast::<AnyObject>(),
            &*Retained::as_ptr(&v_false).cast::<AnyObject>(),
        ];
        let settings = NSDictionary::from_slices(&keys, &vals);
        let output = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(
            track,
            Some(&settings),
        );
        output.setAlwaysCopiesSampleData(false);
        let output_base: &AVAssetReaderOutput = &output;
        if !reader.canAddOutput(output_base) {
            return Err("AVAssetReader cannot attach audio track output".into());
        }
        reader.addOutput(output_base);
        if !reader.startReading() {
            let detail = reader
                .error()
                .map(|e| format!("{e:?}"))
                .unwrap_or_else(|| "unknown error".into());
            return Err(format!("AVAssetReader audio failed to start: {detail}"));
        }
        Ok((reader, output))
    }
}

/// Decode a video's audio track as interleaved `f32` PCM via macOS AVFoundation.
/// Honors `seek` jumps and waits at EOF for replay or stop, matching Windows/Linux.
pub fn mac_audio_stream(
    src: MediaSrc<'_>,
    seek: &mut dyn FnMut() -> Option<i64>,
    on_format: &mut dyn FnMut(u16, u32),
    on_chunk: &mut dyn FnMut(i64, Vec<f32>) -> bool,
) -> Result<bool, String> {
    let (url_asset, _temp) = open_local_asset(src)?;
    let asset: &AVAsset = &url_asset;
    unsafe {
        let audio_type = AVMediaTypeAudio.ok_or_else(|| "AVMediaTypeAudio unavailable".to_string())?;
        #[allow(deprecated)]
        let tracks = asset.tracksWithMediaType(audio_type);
        let Some(track) = tracks.iter().find(|t| t.isEnabled()).or_else(|| tracks.firstObject()) else {
            return Ok(false);
        };

        let initial_seek = seek();
        let (mut reader, mut output) = build_audio_reader(asset, &track, initial_seek)?;
        let mut format_reported = false;
        let mut ended = false;

        loop {
            if let Some(pos) = seek() {
                reader.cancelReading();
                let (next_reader, next_output) = build_audio_reader(asset, &track, Some(pos))?;
                reader = next_reader;
                output = next_output;
                ended = false;
            }
            if ended {
                if !on_chunk(0, Vec::new()) {
                    reader.cancelReading();
                    return Ok(format_reported);
                }
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            let Some(sample) = output.copyNextSampleBuffer() else {
                ended = true;
                continue;
            };
            if !format_reported {
                if let Some(desc) = CMSampleBufferGetFormatDescription(&sample) {
                    let asbd = CMAudioFormatDescriptionGetStreamBasicDescription(&desc);
                    if !asbd.is_null() {
                        let asbd = &*asbd;
                        let channels = asbd.mChannelsPerFrame.clamp(1, 8) as u16;
                        let rate = (asbd.mSampleRate.round() as u32).max(8000);
                        on_format(channels, rate);
                        format_reported = true;
                    }
                }
            }
            let ts = cmtime_to_100ns(CMSampleBufferGetPresentationTimeStamp(&sample));
            let Some(block_buf) = CMSampleBufferGetDataBuffer(&sample) else {
                continue;
            };
            let byte_len = CMBlockBufferGetDataLength(&block_buf);
            if byte_len < 4 {
                continue;
            }
            let sample_count = byte_len / 4;
            let mut pcm = vec![0.0f32; sample_count];
            let status = CMBlockBufferCopyDataBytes(
                &block_buf,
                0,
                sample_count * 4,
                std::ptr::NonNull::new(pcm.as_mut_ptr().cast()).unwrap(),
            );
            if status != 0 {
                continue;
            }
            if !on_chunk(ts, pcm) {
                reader.cancelReading();
                return Ok(format_reported);
            }
        }
    }
}
