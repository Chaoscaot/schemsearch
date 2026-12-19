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
//! handle. `Schematic.java` guards each handle with a read-write lock, so a
//! handle is never freed while a search uses it.
//!
//! No panic or Rust error crosses the FFI boundary. Each entry point turns a
//! failure into a pending Java exception and returns a dummy value.

use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jboolean, jfloat, jfloatArray, jintArray, jlong, JNI_FALSE};
use jni::JNIEnv;
use schemsearch_files::SpongeSchematic;
use schemsearch_lib::search::tuning::{search_tuned, Tuning};
use schemsearch_lib::SearchBehavior;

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
pub extern "system" fn Java_de_chaoscaot_schemsearch_Native_loadFile<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    path: JString<'local>,
) -> jlong {
    guard(&mut env, 0, |env| {
        let path: String = env.get_string(&path)?.into();
        let schematic = SpongeSchematic::load(&PathBuf::from(&path))
            .map_err(|e| Error::Io(format!("{path}: {e}")))?;
        Ok(into_handle(schematic))
    })
}

#[no_mangle]
pub extern "system" fn Java_de_chaoscaot_schemsearch_Native_loadBytes<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    bytes: JByteArray<'local>,
) -> jlong {
    guard(&mut env, 0, |env| {
        let bytes = env.convert_byte_array(&bytes)?;
        let schematic = SpongeSchematic::load_bytes(&bytes).map_err(Error::Io)?;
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
        // SAFETY: Schematic.java passes a live handle while holding its lock.
        let s = unsafe { schematic(handle)? };
        let dims = [s.width as i32, s.height as i32, s.length as i32];
        let array = env.new_int_array(3)?;
        env.set_int_array_region(&array, 0, &dims)?;
        Ok(array.into_raw())
    })
}

#[no_mangle]
pub extern "system" fn Java_de_chaoscaot_schemsearch_Native_free<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) {
    if handle != 0 {
        // SAFETY: Schematic.java frees each handle once, under its write lock.
        drop(unsafe { Box::from_raw(handle as *mut SpongeSchematic) });
    }
}

/// Returns matches flattened as `[x, y, z, percent, x, y, z, percent, ...]`.
/// Coordinates are `u16`, so `f32` holds them exactly.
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
) -> jfloatArray {
    guard(&mut env, std::ptr::null_mut(), |env| {
        // SAFETY: Schematic.java passes live handles while holding their locks.
        let (schem, pattern) = unsafe { (schematic(schematic_handle)?, schematic(pattern_handle)?) };
        let behavior = SearchBehavior {
            ignore_block_data: ignore_block_data != JNI_FALSE,
            ignore_block_entities: true,
            ignore_air: ignore_air != JNI_FALSE,
            air_as_any: air_as_any != JNI_FALSE,
            ignore_entities: true,
            threshold,
            invalid_nbt: false,
        };
        // Same as schemsearch_lib::search, but borrows the schematic so the
        // handle stays reusable.
        let matches = search_tuned(schem, pattern, behavior, &Tuning::default());
        let flat: Vec<f32> = matches
            .iter()
            .flat_map(|m| [m.x as f32, m.y as f32, m.z as f32, m.percent])
            .collect();
        let len = i32::try_from(flat.len())
            .map_err(|_| Error::Argument(format!("too many matches: {}", matches.len())))?;
        let array = env.new_float_array(len)?;
        env.set_float_array_region(&array, 0, &flat)?;
        Ok(array.into_raw())
    })
}
