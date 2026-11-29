// SPDX-License-Identifier: MIT
//! Self-developed QR-card analysis and RAW RFB pixels; no QQ protocol changes.

use jni::objects::{JByteArray, JClass, JIntArray};
use jni::sys::{jint, jintArray, jlongArray};
use jni::JNIEnv;
use std::cell::RefCell;

const MAX_PIXELS: usize = 16_777_216;
const MAX_EDGE: jint = 16_384;
const MAX_RFB_SLAB_BYTES: usize = 256 * 1024;

struct RfbScratch {
    bytes: Vec<i8>,
    pixels: Vec<i32>,
}

impl Default for RfbScratch {
    fn default() -> Self {
        Self {
            bytes: vec![0; MAX_RFB_SLAB_BYTES],
            pixels: vec![0; MAX_RFB_SLAB_BYTES / 4],
        }
    }
}

thread_local! {
    // Each RFB reader reuses its small conversion buffers across frames. No JNI
    // pointer or Java object survives a call, and each cache is capped at 512 KiB.
    static RFB_SCRATCH: RefCell<RfbScratch> = RefCell::new(RfbScratch::default());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bounds {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Bounds {
    fn width(self) -> usize {
        self.right - self.left + 1
    }

    fn height(self) -> usize {
        self.bottom - self.top + 1
    }

    fn padded(self, margin: usize, width: usize, height: usize) -> Self {
        Self {
            left: self.left.saturating_sub(margin),
            top: self.top.saturating_sub(margin),
            right: (self.right + margin).min(width - 1),
            bottom: (self.bottom + margin).min(height - 1),
        }
    }
}

fn dimensions(width: jint, height: jint) -> Result<(usize, usize, usize), String> {
    if width <= 0 || height <= 0 || width > MAX_EDGE || height > MAX_EDGE {
        return Err("Image dimensions must be positive and at most 16384 per edge".into());
    }
    let (width, height) = (width as usize, height as usize);
    let size = width
        .checked_mul(height)
        .filter(|size| *size <= MAX_PIXELS)
        .ok_or("Image dimensions exceed the supported limit")?;
    Ok((width, height, size))
}

fn validate_pixels(env: &JNIEnv<'_>, pixels: &JIntArray<'_>, size: usize) -> Result<(), String> {
    if (env.get_array_length(pixels).map_err(|e| e.to_string())? as usize) < size {
        return Err("Image array is smaller than its dimensions".into());
    }
    Ok(())
}

fn read_luminance(
    env: &JNIEnv<'_>,
    pixels: &JIntArray<'_>,
    size: usize,
) -> Result<Vec<u8>, String> {
    validate_pixels(env, pixels, size)?;
    // Read bounded ARGB slabs into reusable scratch. Retain only the one-byte
    // luminance map used by both finding and hashing, never a full ARGB clone.
    let mut scratch = vec![0; size.min(16_384)];
    let mut values = vec![0; size];
    for (slab, output) in values.chunks_mut(scratch.len()).enumerate() {
        let input = &mut scratch[..output.len()];
        env.get_int_array_region(pixels, (slab * 16_384) as jint, input)
            .map_err(|e| e.to_string())?;
        for (destination, pixel) in output.iter_mut().zip(input.iter()) {
            *destination = luminance(*pixel);
        }
    }
    Ok(values)
}

fn luminance(pixel: i32) -> u8 {
    let pixel = pixel as u32;
    ((((pixel >> 16) & 255) * 54 + ((pixel >> 8) & 255) * 183 + (pixel & 255) * 19) >> 8) as u8
}

fn median_lit(values: &[u8]) -> u8 {
    let step = (values.len() / 80_000).max(1);
    let mut samples: Vec<_> = values
        .iter()
        .step_by(step)
        .copied()
        .filter(|v| *v >= 40)
        .collect();
    if samples.is_empty() {
        return 0;
    }
    let middle = (samples.len() - 1) / 2;
    *samples.select_nth_unstable(middle).1
}

fn region_variance(values: &[u8], width: usize, bounds: Bounds) -> f64 {
    let mut count = 0;
    let mut sum = 0.0;
    let mut sum_sq = 0.0;
    for y in (bounds.top..=bounds.bottom).step_by(2) {
        for x in (bounds.left..=bounds.right).step_by(2) {
            let value = values[y * width + x] as f64;
            sum += value;
            sum_sq += value * value;
            count += 1;
        }
    }
    if count < 8 {
        0.0
    } else {
        let mean = sum / count as f64;
        sum_sq / count as f64 - mean * mean
    }
}

fn locate(width: usize, height: usize, values: &[u8]) -> Option<Bounds> {
    if width < 32 || height < 32 {
        return None;
    }
    let cell = (width.min(height) / 90).clamp(4, 8);
    let columns = width.div_ceil(cell);
    let rows = height.div_ceil(cell);
    if values.iter().filter(|value| **value >= 40).count() < 64 {
        return None;
    }
    let median = median_lit(values) as u16;
    let white_threshold = if median >= 248 {
        (median - 8).max(230)
    } else {
        248.max(median + 8)
    };
    let mut mask = vec![false; columns * rows];
    for cy in 0..rows {
        let (y0, y1) = (cy * cell, height.min((cy + 1) * cell));
        for cx in 0..columns {
            let (x0, x1) = (cx * cell, width.min((cx + 1) * cell));
            let mut white = 0;
            for y in y0..y1 {
                for x in x0..x1 {
                    if values[y * width + x] as u16 >= white_threshold {
                        white += 1;
                    }
                }
            }
            mask[cy * columns + cx] = white * 100 >= (y1 - y0) * (x1 - x0) * 15;
        }
    }
    let mut seen = vec![false; columns * rows];
    let mut stack = Vec::new();
    let mut best = None;
    let mut best_score = 0.0;
    for start_y in 0..rows {
        for start_x in 0..columns {
            let start = start_y * columns + start_x;
            if !mask[start] || seen[start] {
                continue;
            }
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (start_x, start_x, start_y, start_y);
            let mut area = 0;
            stack.push((start_x, start_y));
            seen[start] = true;
            while let Some((cx, cy)) = stack.pop() {
                area += 1;
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);
                let neighbours = [
                    (cx as isize + 1, cy as isize),
                    (cx as isize - 1, cy as isize),
                    (cx as isize, cy as isize + 1),
                    (cx as isize, cy as isize - 1),
                ];
                for (nx, ny) in neighbours {
                    if nx < 0 || ny < 0 || nx as usize >= columns || ny as usize >= rows {
                        continue;
                    }
                    let (nx, ny) = (nx as usize, ny as usize);
                    let index = ny * columns + nx;
                    if mask[index] && !seen[index] {
                        seen[index] = true;
                        stack.push((nx, ny));
                    }
                }
            }
            if area < 8 {
                continue;
            }
            let (box_width, box_height) = (max_x - min_x + 1, max_y - min_y + 1);
            let aspect = box_width.max(box_height) as f64 / box_width.min(box_height) as f64;
            if aspect > 1.6 {
                continue;
            }
            let bounds = Bounds {
                left: min_x * cell,
                top: min_y * cell,
                right: (width - 1).min((max_x + 1) * cell - 1),
                bottom: (height - 1).min((max_y + 1) * cell - 1),
            };
            if bounds.width().min(bounds.height()) < width.min(height) / 8
                && bounds.width().min(bounds.height()) < 96
            {
                continue;
            }
            let fill = area as f64 / (box_width * box_height) as f64;
            if region_variance(values, width, bounds) < 200.0 {
                continue;
            }
            let square = if aspect <= 1.2 {
                1.0
            } else if aspect <= 1.45 {
                0.6
            } else {
                0.25
            };
            let score = area as f64 * square * if fill >= 0.4 { 1.0 } else { 0.5 };
            if score > best_score {
                best_score = score;
                let pad = 4.max((bounds.width().max(bounds.height()) as f64 * 0.03) as usize);
                best = Some(bounds.padded(pad, width, height));
            }
        }
    }
    best
}

fn hash_region(width: usize, values: &[u8], bounds: Bounds) -> u64 {
    let mut hash =
        0x9e3779b97f4a7c15_u64 ^ bounds.width() as u64 ^ ((bounds.height() as u64) << 16);
    for y in 0..32 {
        let sy = bounds.top + y * bounds.height() / 32;
        for x in 0..32 {
            let sx = bounds.left + x * bounds.width() / 32;
            hash = hash.wrapping_mul(1_099_511_628_211) ^ values[sy * width + sx] as u64;
        }
    }
    hash
}

fn crop_scale<F>(
    bounds: Bounds,
    out_width: usize,
    out_height: usize,
    margin: usize,
    mut read_row: F,
) -> Result<Vec<i32>, String>
where
    F: FnMut(usize, &mut [i32]) -> Result<(), String>,
{
    let total_width = out_width + margin * 2;
    let total_height = out_height + margin * 2;
    let mut output = vec![-1; total_width * total_height];
    let mut source_row = vec![0; bounds.width()];
    let mut previous_y = None;
    for y in 0..out_height {
        let sy = bounds.top + y * bounds.height() / out_height;
        if previous_y != Some(sy) {
            read_row(sy, &mut source_row)?;
            previous_y = Some(sy);
        }
        let destination = (y + margin) * total_width + margin;
        for x in 0..out_width {
            output[destination + x] = source_row[x * bounds.width() / out_width];
        }
    }
    Ok(output)
}

#[no_mangle]
pub extern "system" fn Java_io_astrbot_android_core_NativeImage_analyzeQrNative(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    width: jint,
    height: jint,
    pixels: JIntArray<'_>,
) -> jlongArray {
    crate::jni_call(&mut env, |env| {
        let (width, height, size) = dimensions(width, height)?;
        let values = read_luminance(env, &pixels, size)?;
        let located = locate(width, height, &values);
        let bounds = located.unwrap_or(Bounds {
            left: 0,
            top: 0,
            right: width - 1,
            bottom: height - 1,
        });
        let mut result = [-1; 5];
        if let Some(bounds) = located {
            result[0] = bounds.left as i64;
            result[1] = bounds.top as i64;
            result[2] = bounds.right as i64;
            result[3] = bounds.bottom as i64;
        }
        result[4] = hash_region(width, &values, bounds) as i64;
        let array = env.new_long_array(5).map_err(|e| e.to_string())?;
        env.set_long_array_region(&array, 0, &result)
            .map_err(|e| e.to_string())?;
        Ok(array.into_raw())
    })
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_io_astrbot_android_core_NativeImage_cropScale(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    width: jint,
    height: jint,
    pixels: JIntArray<'_>,
    left: jint,
    top: jint,
    crop_width: jint,
    crop_height: jint,
    output_width: jint,
    output_height: jint,
    margin: jint,
) -> jintArray {
    crate::jni_call(&mut env, |env| {
        let (width, height, size) = dimensions(width, height)?;
        let (crop_width, crop_height, _) = dimensions(crop_width, crop_height)?;
        let (output_width, output_height, _) = dimensions(output_width, output_height)?;
        if left < 0 || top < 0 || !(0..=4096).contains(&margin) {
            return Err("Invalid crop coordinates or margin".into());
        }
        let (left, top, margin) = (left as usize, top as usize, margin as usize);
        if left + crop_width > width || top + crop_height > height {
            return Err("Crop lies outside the source image".into());
        }
        let total = (output_width + margin * 2)
            .checked_mul(output_height + margin * 2)
            .filter(|value| *value <= MAX_PIXELS)
            .ok_or("Scaled image exceeds the supported limit")?;
        validate_pixels(env, &pixels, size)?;
        let result = crop_scale(
            Bounds {
                left,
                top,
                right: left + crop_width - 1,
                bottom: top + crop_height - 1,
            },
            output_width,
            output_height,
            margin,
            |source_y, row| {
                env.get_int_array_region(&pixels, (source_y * width + left) as jint, row)
                    .map_err(|e| e.to_string())
            },
        )?;
        let array = env
            .new_int_array(total as jint)
            .map_err(|e| e.to_string())?;
        env.set_int_array_region(&array, 0, &result)
            .map_err(|e| e.to_string())?;
        Ok(array.into_raw())
    })
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_io_astrbot_android_core_NativeImage_blitBgra(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    bytes: JByteArray<'_>,
    byte_count: jint,
    pixels: JIntArray<'_>,
    frame_width: jint,
    frame_height: jint,
    x: jint,
    y: jint,
    width: jint,
    height: jint,
) {
    crate::jni_call(&mut env, |env| {
        let (frame_width, frame_height, frame_size) = dimensions(frame_width, frame_height)?;
        let (width, height, size) = dimensions(width, height)?;
        if x < 0 || y < 0 || x as usize + width > frame_width || y as usize + height > frame_height
        {
            return Err("RFB rectangle lies outside the framebuffer".into());
        }
        if byte_count < 0
            || byte_count as usize > MAX_RFB_SLAB_BYTES
            || byte_count as usize != size * 4
            || env.get_array_length(&bytes).map_err(|e| e.to_string())? < byte_count
            || (env.get_array_length(&pixels).map_err(|e| e.to_string())? as usize) < frame_size
        {
            return Err("Invalid RFB input or framebuffer length".into());
        }
        RFB_SCRATCH.with(|slot| {
            let mut scratch = slot.borrow_mut();
            let RfbScratch {
                bytes: source,
                pixels: converted,
            } = &mut *scratch;
            let source = &mut source[..byte_count as usize];
            let converted = &mut converted[..size];
            env.get_byte_array_region(&bytes, 0, source)
                .map_err(|e| e.to_string())?;
            for (pixel, destination) in source.chunks_exact(4).zip(converted.iter_mut()) {
                *destination = (0xff000000_u32
                    | ((pixel[2] as u8 as u32) << 16)
                    | ((pixel[1] as u8 as u32) << 8)
                    | pixel[0] as u8 as u32) as i32;
            }
            let (x, y) = (x as usize, y as usize);
            if width == frame_width {
                env.set_int_array_region(&pixels, (y * frame_width) as jint, converted)
                    .map_err(|e| e.to_string())?;
            } else {
                for row in 0..height {
                    env.set_int_array_region(
                        &pixels,
                        ((y + row) * frame_width + x) as jint,
                        &converted[row * width..(row + 1) * width],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            Ok(())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luminance_ignores_alpha_and_uses_previous_weights() {
        assert_eq!(luminance(0x00ff0000), 53);
        assert_eq!(luminance(0x0000ff00), 182);
        assert_eq!(luminance(0x000000ff), 18);
        assert_eq!(luminance(-1), 255);
        assert_eq!(luminance(0x00123456), luminance(0xff123456_u32 as i32));
    }

    #[test]
    fn bounds_and_scaling_preserve_pixels_and_white_padding() {
        let source = (0..20).collect::<Vec<_>>();
        let bounds = Bounds {
            left: 1,
            top: 1,
            right: 2,
            bottom: 2,
        };
        let result = crop_scale(bounds, 4, 4, 1, |y, row| {
            row.copy_from_slice(&source[y * 5 + 1..y * 5 + 3]);
            Ok(())
        })
        .unwrap();
        assert_eq!(result.len(), 36);
        assert_eq!(&result[7..11], &[6, 6, 7, 7]);
        assert_eq!(&result[19..23], &[11, 11, 12, 12]);
        assert!(result[..6].iter().all(|pixel| *pixel == -1));
        assert_eq!(
            bounds.padded(50, 5, 4),
            Bounds {
                left: 0,
                top: 0,
                right: 4,
                bottom: 3
            }
        );
    }

    #[test]
    fn crop_reads_only_selected_rows_and_reuses_repeated_rows() {
        let bounds = Bounds {
            left: 100,
            top: 300,
            right: 103,
            bottom: 303,
        };
        let mut rows = Vec::new();
        let result = crop_scale(bounds, 8, 8, 0, |y, row| {
            rows.push(y);
            assert_eq!(row.len(), 4);
            row.fill(y as i32);
            Ok(())
        })
        .unwrap();
        assert_eq!(rows, [300, 301, 302, 303]);
        assert_eq!(&result[..16], &[300; 16]);

        rows.clear();
        crop_scale(bounds, 2, 2, 0, |y, row| {
            rows.push(y);
            row.fill(0);
            Ok(())
        })
        .unwrap();
        assert_eq!(rows, [300, 302]);
    }

    #[test]
    fn finder_rejects_flat_and_dark_frames() {
        assert_eq!(locate(128, 128, &vec![255; 128 * 128]), None);
        assert_eq!(locate(128, 128, &vec![0; 128 * 128]), None);
        assert_eq!(locate(16, 16, &vec![255; 16 * 16]), None);
    }

    #[test]
    fn finder_retains_square_card_and_hash_changes_with_content() {
        let (width, height) = (320, 240);
        let mut pixels = vec![48; width * height];
        for y in 60..180 {
            for x in 100..220 {
                pixels[y * width + x] = if (x / 6 + y / 6) % 5 == 0 { 32 } else { 255 };
            }
        }
        let bounds = locate(width, height, &pixels).expect("white QR card");
        assert!(
            bounds.left <= 100 && bounds.top <= 60 && bounds.right >= 219 && bounds.bottom >= 179
        );
        let first = hash_region(width, &pixels, bounds);
        pixels.fill(0);
        assert_ne!(first, hash_region(width, &pixels, bounds));
    }

    #[test]
    fn dimension_validation_prevents_overflow_and_oversized_allocations() {
        assert!(dimensions(i32::MAX, i32::MAX).is_err());
        assert!(dimensions(-1, 128).is_err());
        assert!(dimensions(128, 0).is_err());
        assert_eq!(dimensions(4096, 1024).unwrap().2, 4_194_304);
    }
}
