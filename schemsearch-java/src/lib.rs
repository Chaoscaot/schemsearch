/*
 * Copyright (C) 2023  Chaoscaot
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published
 * by the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program.  If not, see <https://www.gnu.org/licenses/>.
 */

//! JNI bindings for `de.chaoscaot.schemsearch.Native`.
//!
//! Schematics live on the Rust heap. Java holds the pointer as a `long`
//! handle. `Schematic.java` counts the searches using each handle and frees it
//! only after it is closed and the last search has finished.
//!
//! No panic or Rust error crosses the FFI boundary. Each entry point turns a
//! failure into a pending Java exception and returns a dummy value.

use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};

use jni::objects::{JByteArray, JClass};
use jni::sys::{jboolean, jfloat, jfloatArray, jint, jintArray, jlong, JNI_FALSE};
use jni::JNIEnv;
use schemsearch_files::SpongeSchematic;
use schemsearch_lib::search::search_ref;
use schemsearch_lib::SearchBehavior;

// Java threads share handles, so the schematic must be safe to share.
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<SpongeSchematic>();
};

enum Error {
    Io(String),
    Argument(String),
    /// A JNI call failed. It usually left a Java exception pending already.
    Jni(jni::errors::Error),
}

impl From<jni::errors::Error> for Error {
    fn from(e: jni::errors::Error) -> Self {
        Error::Jni(e)
    }
}

fn throw(env: &mut JNIEnv, class: &str, msg: &str) {
    if env.exception_check().unwrap_or(true) {
        return;
    }
    // If throwing fails, the JVM already has an exception pending.
    let _ = env.throw_new(class, msg);
}

fn panic_message(payload: &(dyn Any + Send)) -> &str {
    if let Some(s) = payload.downcast_ref::<&str>() {
        s
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s
    } else {
        "unknown panic"
    }
}

/// Run `f`. On error or panic, throw a Java exception and return `fallback`.
fn guard<'local, T>(
    env: &mut JNIEnv<'local>,
    fallback: T,
    f: impl FnOnce(&mut JNIEnv<'local>) -> Result<T, Error>,
) -> T {
    match catch_unwind(AssertUnwindSafe(|| f(env))) {
        Ok(Ok(value)) => value,
        Ok(Err(Error::Io(msg))) => {
            throw(env, "java/io/IOException", &msg);
            fallback
        }
        Ok(Err(Error::Argument(msg))) => {
            throw(env, "java/lang/IllegalArgumentException", &msg);
            fallback
        }
        Ok(Err(Error::Jni(e))) => {
            throw(env, "java/lang/RuntimeException", &format!("JNI error: {e}"));
            fallback
        }
        Err(payload) => {
            let msg = format!("schemsearch panicked: {}", panic_message(&*payload));
            throw(env, "java/lang/RuntimeException", &msg);
            fallback
        }
    }
}

fn into_handle(schematic: SpongeSchematic) -> jlong {
    Box::into_raw(Box::new(schematic)) as jlong
}

/// # Safety
/// `handle` must come from [`into_handle`] and must not have been freed.
unsafe fn schematic<'a>(handle: jlong) -> Result<&'a SpongeSchematic, Error> {
    if handle == 0 {
        return Err(Error::Argument("schematic handle is null".into()));
    }
    Ok(&*(handle as *const SpongeSchematic))
}

#[no_mangle]
pub extern "system" fn Java_de_chaoscaot_schemsearch_Native_loadBytes<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    bytes: JByteArray<'local>,
) -> jlong {
    guard(&mut env, 0, |env| {
        let bytes = env.convert_byte_array(&bytes)?;
        // The decoder panics on some malformed data; report that as an invalid file.
        let schematic = catch_unwind(|| SpongeSchematic::load_bytes(&bytes))
            .map_err(|p| Error::Io(format!("invalid schematic: {}", panic_message(&*p))))?
            .map_err(Error::Io)?;
        Ok(into_handle(schematic))
    })
}

/// Returns `[width, height, length]`.
#[no_mangle]
pub extern "system" fn Java_de_chaoscaot_schemsearch_Native_dimensions<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) -> jintArray {
    guard(&mut env, std::ptr::null_mut(), |env| {
        // SAFETY: called once from the Schematic constructor on a freshly loaded handle.
        let s = unsafe { schematic(handle)? };
        let dims = [s.width as i32, s.height as i32, s.length as i32];
        let array = env.new_int_array(3)?;
        env.set_int_array_region(&array, 0, &dims)?;
        Ok(array.into_raw())
    })
}

#[no_mangle]
pub extern "system" fn Java_de_chaoscaot_schemsearch_Native_free<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) {
    guard(&mut env, (), |_| {
        if handle != 0 {
            // SAFETY: Schematic.java frees each handle once, after its last search.
            drop(unsafe { Box::from_raw(handle as *mut SpongeSchematic) });
        }
        Ok(())
    })
}

/// Legacy 7-argument JNI entry point kept for ABI compatibility with older JARs.
/// Uses the previous block-only defaults (`ignore_block_entities = true`, `ignore_entities = true`).
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_de_chaoscaot_schemsearch_Native_search<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    schematic_handle: jlong,
    pattern_handle: jlong,
    ignore_block_data: jboolean,
    ignore_air: jboolean,
    air_as_any: jboolean,
    threshold: jfloat,
    limit: jint,
) -> jfloatArray {
    run_jni_search(
        &mut env,
        schematic_handle,
        pattern_handle,
        SearchBehavior {
            ignore_block_data: ignore_block_data != JNI_FALSE,
            ignore_block_entities: true,
            ignore_air: ignore_air != JNI_FALSE,
            air_as_any: air_as_any != JNI_FALSE,
            ignore_entities: true,
            threshold,
            invalid_nbt: false,
        },
        limit,
    )
}

/// Returns at most `limit` matches (0 = all), flattened as
/// `[x, y, z, percent, x, y, z, percent, ...]`.
/// Coordinates are `u16`, so `f32` holds them exactly.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_de_chaoscaot_schemsearch_Native_searchV2<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    schematic_handle: jlong,
    pattern_handle: jlong,
    ignore_block_data: jboolean,
    ignore_block_entities: jboolean,
    ignore_air: jboolean,
    air_as_any: jboolean,
    ignore_entities: jboolean,
    threshold: jfloat,
    limit: jint,
) -> jfloatArray {
    run_jni_search(
        &mut env,
        schematic_handle,
        pattern_handle,
        SearchBehavior {
            ignore_block_data: ignore_block_data != JNI_FALSE,
            ignore_block_entities: ignore_block_entities != JNI_FALSE,
            ignore_air: ignore_air != JNI_FALSE,
            air_as_any: air_as_any != JNI_FALSE,
            ignore_entities: ignore_entities != JNI_FALSE,
            threshold,
            invalid_nbt: false,
        },
        limit,
    )
}

fn run_jni_search(
    env: &mut JNIEnv<'_>,
    schematic_handle: jlong,
    pattern_handle: jlong,
    behavior: SearchBehavior,
    limit: jint,
) -> jfloatArray {
    guard(env, std::ptr::null_mut(), |env| {
        // SAFETY: Schematic.java keeps both handles alive until this returns.
        let (schem, pattern) = unsafe { (schematic(schematic_handle)?, schematic(pattern_handle)?) };
        let mut matches = search_ref(schem, pattern, behavior);
        if limit > 0 {
            matches.truncate(limit as usize);
        }
        let len = matches
            .len()
            .checked_mul(4)
            .and_then(|n| i32::try_from(n).ok())
            .ok_or_else(|| {
                Error::Argument(format!("{} matches do not fit in a Java array; set a limit", matches.len()))
            })?;
        let array = env.new_float_array(len)?;
        // Copy in chunks so the result is never held twice in native memory.
        let mut buf = [[0f32; 4]; 256];
        for (i, chunk) in matches.chunks(buf.len()).enumerate() {
            for (dst, m) in buf.iter_mut().zip(chunk) {
                *dst = [m.x as f32, m.y as f32, m.z as f32, m.percent];
            }
            let start = (i * buf.len() * 4) as i32;
            env.set_float_array_region(&array, start, buf[..chunk.len()].as_flattened())?;
        }
        Ok(array.into_raw())
    })
}
