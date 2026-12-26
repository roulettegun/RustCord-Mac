//! CompressToFit video transcoding on macOS using native AVFoundation
//! (`AVAssetReader` + `AVAssetWriter` with VideoToolbox H.264 + AAC MP4).

use super::*;
use discord::model::TempFile;
use objc2::{msg_send, rc::Retained, runtime::AnyObject};
use objc2_av_foundation::{
    AVAsset, AVAssetReader, AVAssetReaderOutput, AVAssetReaderTrackOutput, AVAssetWriter,
    AVAssetWriterInput, AVFileTypeMPEG4, AVMediaTypeAudio, AVMediaTypeVideo, AVURLAsset,
    AVVideoAverageBitRateKey, AVVideoCodecKey, AVVideoCodecTypeH264, AVVideoCompressionPropertiesKey,
    AVVideoHeightKey, AVVideoWidthKey,
};
use objc2_core_audio_types::{kAudioFormatLinearPCM, kAudioFormatMPEG4AAC};
use objc2_core_media::{CMSampleBufferGetPresentationTimeStamp, CMTimeGetSeconds, kCMTimeZero};
use objc2_core_video::{kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};
use std::path::Path;
use std::sync::atomic::AtomicU64;

const LOWEST_VIDEO_BITRATE: u32 = 48_000;

fn temp_file() -> Option<TempFile> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let n = NEXT.fetch_add(1, Relaxed);
    let dir = crate::paths::cache_dir()?.join("compress");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("mac-{}-{n}.mp4", std::process::id()));
    let _ = std::fs::remove_file(&path);
    Some(TempFile::new(path))
}

pub(super) fn transcode(path: &Path, cap: u64, progress: Arc<AtomicU8>) -> Option<Output> {
    // Pass 1: target 90% of cap (leaves container + VBR headroom).
    // If VideoToolbox VBR slightly overshoots `cap`, retry once with scaled budget.
    match transcode_attempt(path, cap, 0.90, &progress) {
        Attempt::Fit(out) => Some(out),
        Attempt::Overshoot(actual) => {
            if progress.load(Relaxed) == CANCELLED {
                return None;
            }
            let ratio = ((cap as f64 / actual as f64) * 0.82).clamp(0.35, 0.80);
            match transcode_attempt(path, cap, ratio, &progress) {
                Attempt::Fit(out) => Some(out),
                _ => None,
            }
        }
        Attempt::Failed => None,
    }
}

enum Attempt {
    Fit(Output),
    Overshoot(u64),
    Failed,
}

fn transcode_attempt(
    path: &Path,
    cap: u64,
    fill_ratio: f64,
    progress: &Arc<AtomicU8>,
) -> Attempt {
    let src_url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let url_asset = unsafe { AVURLAsset::URLAssetWithURL_options(&src_url, None) };
    let asset: &AVAsset = &url_asset;
    let duration = unsafe { CMTimeGetSeconds(asset.duration()) };
    if !duration.is_finite() || duration <= 0.0 {
        return Attempt::Failed;
    }

    let Some(video_type) = (unsafe { AVMediaTypeVideo }) else { return Attempt::Failed };
    let Some(audio_type) = (unsafe { AVMediaTypeAudio }) else { return Attempt::Failed };
    #[allow(deprecated)]
    let video_tracks = unsafe { asset.tracksWithMediaType(video_type) };
    let Some(video_track) = video_tracks.firstObject() else { return Attempt::Failed };
    #[allow(deprecated)]
    let audio_tracks = unsafe { asset.tracksWithMediaType(audio_type) };
    let audio_track = audio_tracks.firstObject();

    let natural: objc2_core_foundation::CGSize = unsafe { msg_send![&*video_track, naturalSize] };
    let (mut w, mut h) = (natural.width.round() as u32, natural.height.round() as u32);
    if w < 2 || h < 2 {
        return Attempt::Failed;
    }

    let budget = (cap as f64 * 8.0 * fill_ratio / duration) as u32;
    let has_audio = audio_track.is_some();
    // Adaptive audio bitrate + channel count for long clips under 10 MB.
    let (audio_bitrate, audio_channels) = if !has_audio {
        (0u32, 0i32)
    } else if budget >= 450_000 {
        (96_000, 2)
    } else if budget >= 200_000 {
        (64_000, 2)
    } else {
        (48_000, 1)
    };
    let Some(video_bitrate) = budget.checked_sub(audio_bitrate) else {
        return Attempt::Failed;
    };
    if video_bitrate < LOWEST_VIDEO_BITRATE {
        return Attempt::Failed;
    }

    // Adaptive resolution cap so lower-bitrate long videos stay crisp instead of blocky.
    let max_h = if video_bitrate >= 1_400_000 {
        1080
    } else if video_bitrate >= 600_000 {
        720
    } else if video_bitrate >= 260_000 {
        480
    } else {
        360
    };
    if h > max_h {
        w = (w * max_h / h) & !1;
        h = max_h;
    }
    w = (w & !1).max(2);
    h = (h & !1).max(2);

    let Some(out) = temp_file() else { return Attempt::Failed };
    let dst_url = NSURL::fileURLWithPath(&NSString::from_str(&out.path().to_string_lossy()));
    let Some(file_type) = (unsafe { AVFileTypeMPEG4 }) else { return Attempt::Failed };

    let ok = (|| -> Option<()> {
        unsafe {
            let reader = AVAssetReader::assetReaderWithAsset_error(asset).ok()?;
            let writer = AVAssetWriter::assetWriterWithURL_fileType_error(&dst_url, file_type).ok()?;

            // Video reader output (BGRA)
            let k_pix: &NSString = &*(kCVPixelBufferPixelFormatTypeKey as *const _ as *const NSString);
            let v_pix = NSNumber::numberWithUnsignedInt(kCVPixelFormatType_32BGRA);
            let v_pix_obj: &AnyObject = &*Retained::as_ptr(&v_pix).cast::<AnyObject>();
            let v_read_dict = NSDictionary::from_slices(&[k_pix], &[v_pix_obj]);
            let v_read_out = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(
                &video_track,
                Some(&v_read_dict),
            );
            let v_read_base: &AVAssetReaderOutput = &v_read_out;
            if !reader.canAddOutput(v_read_base) {
                return None;
            }
            reader.addOutput(v_read_base);

            // Video writer input (H.264 VideoToolbox) + preserve rotation transform
            let k_codec = AVVideoCodecKey?;
            let k_w = AVVideoWidthKey?;
            let k_h = AVVideoHeightKey?;
            let k_comp = AVVideoCompressionPropertiesKey?;
            let k_br = AVVideoAverageBitRateKey?;
            let codec_h264 = AVVideoCodecTypeH264?;

            let v_br = NSNumber::numberWithUnsignedInt(video_bitrate);
            let comp_dict = NSDictionary::from_slices(
                &[k_br],
                &[&*Retained::as_ptr(&v_br).cast::<AnyObject>()],
            );
            let v_w = NSNumber::numberWithUnsignedInt(w);
            let v_h = NSNumber::numberWithUnsignedInt(h);
            let v_write_dict = NSDictionary::from_slices(
                &[k_codec, k_w, k_h, k_comp],
                &[
                    &*(codec_h264 as *const NSString).cast::<AnyObject>(),
                    &*Retained::as_ptr(&v_w).cast::<AnyObject>(),
                    &*Retained::as_ptr(&v_h).cast::<AnyObject>(),
                    &*Retained::as_ptr(&comp_dict).cast::<AnyObject>(),
                ],
            );
            let v_write_in = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
                video_type,
                Some(&v_write_dict),
            );
            let transform: objc2_core_foundation::CGAffineTransform =
                msg_send![&*video_track, preferredTransform];
            let _: () = msg_send![&*v_write_in, setTransform: transform];
            if !writer.canAddInput(&v_write_in) {
                return None;
            }
            writer.addInput(&v_write_in);

            // Optional audio reader/writer (Linear PCM -> AAC)
            let audio_pair = if let Some(ref atrack) = audio_track {
                let k_fmt = NSString::from_str("AVFormatIDKey");
                let k_bits = NSString::from_str("AVLinearPCMBitDepthKey");
                let k_float = NSString::from_str("AVLinearPCMIsFloatKey");
                let k_big = NSString::from_str("AVLinearPCMIsBigEndianKey");
                let k_non_int = NSString::from_str("AVLinearPCMIsNonInterleaved");
                let v_pcm = NSNumber::numberWithUnsignedInt(kAudioFormatLinearPCM);
                let v_16 = NSNumber::numberWithInt(16);
                let v_false = NSNumber::numberWithBool(false);
                let a_read_dict = NSDictionary::from_slices(
                    &[&*k_fmt, &*k_bits, &*k_float, &*k_big, &*k_non_int],
                    &[
                        &*Retained::as_ptr(&v_pcm).cast::<AnyObject>(),
                        &*Retained::as_ptr(&v_16).cast::<AnyObject>(),
                        &*Retained::as_ptr(&v_false).cast::<AnyObject>(),
                        &*Retained::as_ptr(&v_false).cast::<AnyObject>(),
                        &*Retained::as_ptr(&v_false).cast::<AnyObject>(),
                    ],
                );
                let a_read_out = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(
                    atrack,
                    Some(&a_read_dict),
                );

                let k_abr = NSString::from_str("AVEncoderBitRateKey");
                let k_ch = NSString::from_str("AVNumberOfChannelsKey");
                let k_sr = NSString::from_str("AVSampleRateKey");
                let v_aac = NSNumber::numberWithUnsignedInt(kAudioFormatMPEG4AAC);
                let v_abr = NSNumber::numberWithUnsignedInt(audio_bitrate);
                let v_ch = NSNumber::numberWithInt(audio_channels);
                let v_sr = NSNumber::numberWithInt(48_000);
                let a_write_dict = NSDictionary::from_slices(
                    &[&*k_fmt, &*k_abr, &*k_ch, &*k_sr],
                    &[
                        &*Retained::as_ptr(&v_aac).cast::<AnyObject>(),
                        &*Retained::as_ptr(&v_abr).cast::<AnyObject>(),
                        &*Retained::as_ptr(&v_ch).cast::<AnyObject>(),
                        &*Retained::as_ptr(&v_sr).cast::<AnyObject>(),
                    ],
                );
                let a_write_in = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
                    audio_type,
                    Some(&a_write_dict),
                );
                let a_read_base: &AVAssetReaderOutput = &a_read_out;
                if reader.canAddOutput(a_read_base) && writer.canAddInput(&a_write_in) {
                    reader.addOutput(a_read_base);
                    writer.addInput(&a_write_in);
                    Some((a_read_out, a_write_in))
                } else {
                    None
                }
            } else {
                None
            };

            if !writer.startWriting() || !reader.startReading() {
                return None;
            }
            writer.startSessionAtSourceTime(kCMTimeZero);

            let mut video_done = false;
            let mut audio_done = audio_pair.is_none();

            while !video_done || !audio_done {
                if progress.load(Relaxed) == CANCELLED {
                    reader.cancelReading();
                    writer.cancelWriting();
                    return None;
                }
                if !video_done && v_write_in.isReadyForMoreMediaData() {
                    if let Some(sample) = v_read_out.copyNextSampleBuffer() {
                        let pts = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(&sample));
                        if pts.is_finite() && duration > 0.0 {
                            let pct = ((pts / duration) * 98.0).clamp(0.0, 98.0) as u8;
                            let _ = progress.compare_exchange(
                                progress.load(Relaxed),
                                pct,
                                Relaxed,
                                Relaxed,
                            );
                        }
                        let _ = v_write_in.appendSampleBuffer(&sample);
                    } else {
                        v_write_in.markAsFinished();
                        video_done = true;
                    }
                }
                if let Some((ref a_read, ref a_write)) = audio_pair {
                    if !audio_done && a_write.isReadyForMoreMediaData() {
                        if let Some(sample) = a_read.copyNextSampleBuffer() {
                            let _ = a_write.appendSampleBuffer(&sample);
                        } else {
                            a_write.markAsFinished();
                            audio_done = true;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(1));
            }

            let done_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let done_clone = done_flag.clone();
            let finish_block = block2::RcBlock::new(move || {
                done_clone.store(true, std::sync::atomic::Ordering::Release);
            });
            writer.finishWritingWithCompletionHandler(&finish_block);
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            while !done_flag.load(std::sync::atomic::Ordering::Acquire)
                && std::time::Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Some(())
        }
    })();

    if ok.is_none() {
        return Attempt::Failed;
    }

    let Ok(meta) = out.path().metadata() else {
        return Attempt::Failed;
    };
    let size = meta.len();
    if size > 0 && size < cap {
        Attempt::Fit(Output {
            data: UploadData::Temporary(Arc::new(out)),
            size,
            extension: "mp4",
        })
    } else if size >= cap {
        Attempt::Overshoot(size)
    } else {
        Attempt::Failed
    }
}
