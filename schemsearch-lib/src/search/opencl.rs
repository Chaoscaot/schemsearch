//! Optional OpenCL scan backend. Preparation, pruning and scoring stay on the CPU.
mod ffi;

use super::{kernel::Code, plan::Plan, tuning, Hit};
use crate::{Match, SearchBehavior};
use ffi::{Api, Handle};
use schemsearch_files::SpongeSchematic;
use std::{
    mem::{size_of, size_of_val},
    ptr::{null, null_mut},
    sync::Mutex,
};

fn check(status: i32, operation: &str) -> Result<(), String> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("{operation} failed with OpenCL error {status}"))
    }
}

// Owned OpenCL references never escape this module. Locals drop before the
// borrowed Api, and the searcher's fields drop in declaration order.
struct Object {
    raw: Handle,
    release: unsafe extern "system" fn(Handle) -> i32,
}

impl Object {
    fn new(
        operation: &str,
        release: unsafe extern "system" fn(Handle) -> i32,
        create: impl FnOnce(*mut i32) -> Handle,
    ) -> Result<Self, String> {
        let mut status = 0;
        let raw = create(&mut status);
        check(status, operation)?;
        if raw.is_null() {
            return Err(format!("{operation} returned a null handle"));
        }
        Ok(Self { raw, release })
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: every successful creation owns exactly one matching release.
        unsafe { (self.release)(self.raw) };
    }
}

fn info_string(query: impl Fn(usize, Handle, *mut usize) -> i32) -> Result<String, String> {
    let mut size = 0;
    check(query(0, null_mut(), &mut size), "query string size")?;
    let mut buf = vec![0u8; size];
    check(
        query(size, buf.as_mut_ptr().cast(), null_mut()),
        "query string",
    )?;
    Ok(String::from_utf8_lossy(&buf)
        .trim_end_matches('\0')
        .to_owned())
}

struct Device {
    id: Handle,
    name: String,
    max_alloc: u64,
    global_mem: u64,
    constant_mem: u64,
}

impl Device {
    fn select(api: &Api) -> Result<Self, String> {
        const GPU: u64 = 1 << 2;
        const ALL: u64 = 0xffff_ffff;
        const DEVICE_NOT_FOUND: i32 = -1;
        const PLATFORM_NOT_FOUND_KHR: i32 = -1001;
        const AVAILABLE: u32 = 0x1027;
        const COMPILER_AVAILABLE: u32 = 0x1028;
        const LITTLE_ENDIAN: u32 = 0x1026;
        const NAME: u32 = 0x102b;
        const DEVICE_VERSION: u32 = 0x102f;
        const OPENCL_C_VERSION: u32 = 0x103d;
        const MAX_ALLOC: u32 = 0x1010;
        const GLOBAL_MEM: u32 = 0x101f;
        const CONSTANT_MEM: u32 = 0x1020;

        // SAFETY: enumerate into arrays sized by the count queries. The
        // scalar queries below use cl_bool (u32) and cl_ulong (u64).
        unsafe {
            let mut count = 0;
            let status = (api.clGetPlatformIDs)(0, null_mut(), &mut count);
            if status == PLATFORM_NOT_FOUND_KHR || (status == 0 && count == 0) {
                return Err("no OpenCL platforms found".into());
            }
            check(status, "clGetPlatformIDs")?;
            let mut platforms = vec![null_mut(); count as usize];
            check(
                (api.clGetPlatformIDs)(count, platforms.as_mut_ptr(), null_mut()),
                "clGetPlatformIDs",
            )?;
            // Search every platform for GPUs before considering other devices.
            for kind in [GPU, ALL] {
                for &platform in &platforms {
                    let status = (api.clGetDeviceIDs)(platform, kind, 0, null_mut(), &mut count);
                    if status == DEVICE_NOT_FOUND {
                        continue;
                    }
                    check(status, "clGetDeviceIDs")?;
                    let mut devices = vec![null_mut(); count as usize];
                    check(
                        (api.clGetDeviceIDs)(
                            platform,
                            kind,
                            count,
                            devices.as_mut_ptr(),
                            null_mut(),
                        ),
                        "clGetDeviceIDs",
                    )?;
                    for id in devices {
                        let flag = |key| {
                            let mut value = 0u32;
                            check(
                                (api.clGetDeviceInfo)(
                                    id,
                                    key,
                                    size_of_val(&value),
                                    (&raw mut value).cast(),
                                    null_mut(),
                                ),
                                "clGetDeviceInfo",
                            )?;
                            Ok::<_, String>(value != 0)
                        };
                        if !flag(AVAILABLE)?
                            || !flag(COMPILER_AVAILABLE)?
                            || flag(LITTLE_ENDIAN)? != cfg!(target_endian = "little")
                        {
                            continue;
                        }
                        let dev_ver = info_string(|n, buf, size| {
                            (api.clGetDeviceInfo)(id, DEVICE_VERSION, n, buf, size)
                        })?;
                        if !supports_opencl_version(&dev_ver, "OpenCL ") {
                            continue;
                        }
                        let c_ver = info_string(|n, buf, size| {
                            (api.clGetDeviceInfo)(id, OPENCL_C_VERSION, n, buf, size)
                        })?;
                        if !supports_opencl_version(&c_ver, "OpenCL C ") {
                            continue;
                        }
                        let bytes = |key| {
                            let mut value = 0u64;
                            check(
                                (api.clGetDeviceInfo)(
                                    id,
                                    key,
                                    size_of_val(&value),
                                    (&raw mut value).cast(),
                                    null_mut(),
                                ),
                                "clGetDeviceInfo",
                            )?;
                            Ok::<_, String>(value)
                        };
                        return Ok(Self {
                            id,
                            name: info_string(|n, buf, size| {
                                (api.clGetDeviceInfo)(id, NAME, n, buf, size)
                            })?,
                            max_alloc: bytes(MAX_ALLOC)?,
                            global_mem: bytes(GLOBAL_MEM)?,
                            constant_mem: bytes(CONSTANT_MEM)?,
                        });
                    }
                }
            }
        }
        Err("no available OpenCL device with a compatible compiler and byte order".into())
    }
}

struct Worker {
    kernels: [Object; 4],
    queue: Object,
}

/// A reusable OpenCL context and compiled scan program shared across searches.
pub struct OpenClSearcher {
    pool: Mutex<Vec<Worker>>,
    program: Object,
    context: Object,
    device: Device,
    api: Api, // unload last, after all release calls
}

// SAFETY: OpenCL 1.2 allows cross-thread use of these handles. The shared
// program is immutable after build. A queue and its kernels are removed from
// the pool for exclusive use across all clSetKernelArg calls and submission.
unsafe impl Send for OpenClSearcher {}
unsafe impl Sync for OpenClSearcher {}

impl OpenClSearcher {
    /// Load OpenCL and compile once, preferring a GPU across all platforms.
    pub fn new() -> Result<Self, String> {
        const BUILD_LOG: u32 = 0x1183;
        let api = Api::load()?;
        let device = Device::select(&api)?;
        let source = include_bytes!("opencl/scan.cl");
        // SAFETY: the device is a root device from this runtime, the source
        // has an explicit byte length, and the build is synchronous.
        unsafe {
            let context = Object::new("clCreateContext", api.clReleaseContext, |err| {
                (api.clCreateContext)(null(), 1, &device.id, None, null_mut(), err)
            })?;
            let program = Object::new("clCreateProgramWithSource", api.clReleaseProgram, |err| {
                (api.clCreateProgramWithSource)(
                    context.raw,
                    1,
                    &source.as_ptr().cast(),
                    &source.len(),
                    err,
                )
            })?;
            let status = (api.clBuildProgram)(
                program.raw,
                1,
                &device.id,
                c"-cl-std=CL1.2".as_ptr(),
                None,
                null_mut(),
            );
            if status != 0 {
                let log = info_string(|n, buf, size| {
                    (api.clGetProgramBuildInfo)(program.raw, device.id, BUILD_LOG, n, buf, size)
                })
                .unwrap_or_default();
                return Err(format!(
                    "clBuildProgram failed on {} ({status}): {log}",
                    device.name
                ));
            }
            Ok(Self {
                pool: Mutex::default(),
                program,
                context,
                device,
                api,
            })
        }
    }

    /// The OpenCL device selected at initialization.
    pub fn device_name(&self) -> &str {
        &self.device.name
    }

    /// Search with the same ordering and scoring as [super::search].
    /// Unsupported plan sizes use the CPU. Driver failures are returned to the caller.
    pub fn search(
        &self,
        schem: &SpongeSchematic,
        pattern_schem: &SpongeSchematic,
        search_behavior: SearchBehavior,
    ) -> Result<Vec<Match>, String> {
        tuning::run(
            schem,
            pattern_schem,
            search_behavior,
            &tuning::Tuning::default(),
            Some(self),
            || {},
        )
    }

    fn worker(&self) -> Result<Worker, String> {
        if let Some(worker) = self.pool.lock().unwrap().pop() {
            return Ok(worker);
        }
        let api = &self.api;
        // SAFETY: the context, device and built program belong to this Api.
        unsafe {
            let queue = Object::new("clCreateCommandQueue", api.clReleaseCommandQueue, |err| {
                (api.clCreateCommandQueue)(self.context.raw, self.device.id, 0, err)
            })?;
            let kernel = |name: &std::ffi::CStr| {
                Object::new("clCreateKernel", api.clReleaseKernel, |err| {
                    (api.clCreateKernel)(self.program.raw, name.as_ptr(), err)
                })
            };
            let kernels = [
                kernel(c"bytes_const")?,
                kernel(c"bytes_global")?,
                kernel(c"words_const")?,
                kernel(c"words_global")?,
            ];
            Ok(Worker { queue, kernels })
        }
    }

    pub(super) fn scan<C: Code>(
        &self,
        plan: &Plan<C>,
        eq: bool,
    ) -> Result<Option<Vec<Hit>>, String> {
        let g = plan.grid;
        let origins = g.origins;
        let count = origins.volume();
        let n = plan.offsets.len();
        // Nonempty full-volume plans have at most one probe and one origin
        // per voxel. This also bounds all device-side uint index arithmetic.
        if size_of::<C>() > 2 || plan.data.len() > u32::MAX as usize || plan.candidates.is_some() {
            return Ok(None);
        }
        let input = size_of_val(plan.data) as u64;
        let probes_size = n as u64 * 8;
        let output = count as u64 * 4;
        if input.max(probes_size).max(output) > self.device.max_alloc
            || input + probes_size + output > self.device.global_mem
            || probes_size.max(output) > isize::MAX as u64
        {
            return Ok(None);
        }
        let probes: Vec<[u32; 2]> = plan
            .offsets
            .iter()
            .zip(&plan.targets)
            .map(|(&offset, &target)| [offset as u32, target.index() as u32])
            .collect();
        let mut counts = vec![0u32; count];
        let worker = self.worker()?;
        let global = probes_size > self.device.constant_mem;
        let kernel = &worker.kernels[2 * usize::from(size_of::<C>() == 2) + usize::from(global)];
        let args = [
            g.s.w as u32,
            g.s.l as u32,
            origins.w as u32,
            origins.l as u32,
            n as u32,
            plan.limit,
            eq as u32,
        ];
        let work = origins.w.div_ceil(4) * origins.l * origins.h;
        let api = &self.api;
        const READ_COPY: u64 = (1 << 2) | (1 << 5); // READ_ONLY | COPY_HOST_PTR
        const WRITE_ONLY: u64 = 1 << 1;
        // SAFETY: COPY_HOST_PTR copies the padded input and packed probes
        // during creation. Each argument is copied immediately. The exact
        // NDRange covers every origin once, with local size chosen by the
        // driver. Blocking readback keeps counts live until the copy finishes.
        unsafe {
            let buffer = |flags, bytes, host| {
                Object::new("clCreateBuffer", api.clReleaseMemObject, |err| {
                    (api.clCreateBuffer)(self.context.raw, flags, bytes, host, err)
                })
            };
            let data = buffer(
                READ_COPY,
                input as usize,
                plan.data.as_ptr().cast_mut().cast(),
            )?;
            let packed = buffer(
                READ_COPY,
                probes_size as usize,
                probes.as_ptr().cast_mut().cast(),
            )?;
            let result = buffer(WRITE_ONLY, output as usize, null_mut())?;
            let arg = |i, size, ptr| {
                check(
                    (api.clSetKernelArg)(kernel.raw, i, size, ptr),
                    "clSetKernelArg",
                )
            };
            arg(0, size_of::<Handle>(), (&raw const data.raw).cast())?;
            arg(1, size_of::<Handle>(), (&raw const packed.raw).cast())?;
            for (i, value) in args.iter().enumerate() {
                arg(
                    2 + i as u32,
                    size_of::<u32>(),
                    std::ptr::from_ref(value).cast(),
                )?;
            }
            arg(9, size_of::<Handle>(), (&raw const result.raw).cast())?;
            let mut kernel_event = null_mut();
            check(
                (api.clEnqueueNDRangeKernel)(
                    worker.queue.raw,
                    kernel.raw,
                    1,
                    null(),
                    &work,
                    null(),
                    0,
                    null(),
                    &mut kernel_event,
                ),
                "clEnqueueNDRangeKernel",
            )?;
            let event = Object {
                raw: kernel_event,
                release: api.clReleaseEvent,
            };
            let status = (api.clEnqueueReadBuffer)(
                worker.queue.raw,
                result.raw,
                1,
                0,
                output as usize,
                counts.as_mut_ptr().cast(),
                1,
                &raw const event.raw,
                null_mut(),
            );
            if status != 0 {
                (api.clFinish)(worker.queue.raw);
                check(status, "clEnqueueReadBuffer")?;
            }
        }
        self.pool.lock().unwrap().push(worker);

        let mut matches = Vec::new();
        for ((y, z, _), row) in g.rows().zip(counts.chunks_exact(origins.w)) {
            for (x, &miss) in row.iter().enumerate() {
                if miss < plan.limit {
                    g.emit(&mut matches, x, y, z, plan.guaranteed + miss as i32);
                }
            }
        }
        Ok(Some(matches))
    }
}

fn supports_opencl_version(version: &str, prefix: &str) -> bool {
    let Some(rest) = version.strip_prefix(prefix) else {
        return false;
    };
    let Some(ver) = rest.split_whitespace().next() else {
        return false;
    };
    let Some((major, minor)) = ver.split_once('.') else {
        return false;
    };
    match (major.parse::<u32>(), minor.parse::<u32>()) {
        (Ok(maj), Ok(min)) => (maj, min) >= (1, 2),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{
        search,
        tests::{behavior, same, schematic},
        tuning::search_reference,
    };
    use rayon::prelude::*;
    use std::path::PathBuf;

    fn device() -> Option<OpenClSearcher> {
        match OpenClSearcher::new() {
            Ok(cl) => {
                eprintln!("Testing OpenCL on {}", cl.device_name());
                Some(cl)
            }
            Err(e)
                if e.contains("could not load the OpenCL runtime")
                    || e.contains("no OpenCL")
                    || e.contains("no available OpenCL device") =>
            {
                eprintln!("Skipping OpenCL test: {e}");
                None
            }
            Err(e) => panic!("OpenCL initialization failed unexpectedly: {e}"),
        }
    }

    fn compare(cl: &OpenClSearcher, s: &SpongeSchematic, p: &SpongeSchematic, b: SearchBehavior) {
        let expected = search_reference(s.clone(), p, b);
        same(&expected, &cl.search(s, p, b).unwrap());
    }

    #[test]
    fn fixtures() {
        let Some(cl) = device() else { return };
        let load = |name: &str| {
            SpongeSchematic::load(&PathBuf::from(format!("../tests/{name}.schem"))).unwrap()
        };
        let ship = load("warships/GreyFly-by-Bosslar");
        let castle = load("gray_castle_complex");
        for (flags, t) in [(0, 0.9), (1, 0.9), (0, 0.5), (2, 0.9), (4, 0.9), (6, 0.9)] {
            compare(&cl, &ship, &castle, behavior(flags, t));
        }
        assert!(!cl.pool.lock().unwrap().is_empty());
        for p in ["iron_block", "endstone_large"] {
            compare(&cl, &ship, &load(p), behavior(0, 0.9));
        }
        compare(&cl, &load("simple"), &load("endstone"), behavior(0, 0.9));
        let s = load("Random");
        let p = load("Pattern");
        for flags in 0..8 {
            for t in [-0.5, 0., 0.5, 0.9, 0.99, 1., f32::NAN] {
                compare(&cl, &s, &p, behavior(flags, t));
            }
        }
    }

    #[test]
    fn wide_counts_and_global_probes() {
        let Some(mut cl) = device() else { return };
        // Exercise both global-memory variants even on large constant caches.
        cl.device.constant_mem = cl.device.constant_mem.min(4096 * 8);
        for keys in [7, 300] {
            let mut s = schematic(264, 1, 256, keys);
            for (i, id) in s.block_data.iter_mut().enumerate() {
                *id = if i % 2 == 0 { keys - 1 } else { 0 };
            }
            let mut p = schematic(258, 1, 256, keys);
            p.block_data.copy_from_slice(&s.block_data[..258 * 256]);
            // Odd origins have 66,048 mismatches. Negative threshold accepts
            // them too, so both comparison and scoring need all 32 bits.
            cl.pool.get_mut().unwrap().clear();
            for t in [-0.1, 0., 0.99] {
                compare(&cl, &s, &p, behavior(0, t));
            }
            assert!(!cl.pool.get_mut().unwrap().is_empty());
        }
    }

    #[test]
    fn dense_and_concurrent() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<OpenClSearcher>();
        let Some(cl) = device() else { return };
        let mut s = schematic(137, 11, 23, 300);
        for (i, id) in s.block_data.iter_mut().enumerate() {
            *id = [299, 2, 0, 1, 299][i % 5];
        }
        let mut p = schematic(5, 1, 1, 300);
        p.block_data.copy_from_slice(&[299, 2, 0, 1, 299]);
        let dense = cl.search(&s, &p, behavior(0, -1.)).unwrap();
        assert_eq!(dense.len(), 133 * 11 * 23);
        same(&dense, &search_reference(s.clone(), &p, behavior(0, -1.)));
        assert!(!cl.pool.lock().unwrap().is_empty());
        rayon::ThreadPoolBuilder::new()
            .num_threads(4)
            .build()
            .unwrap()
            .install(|| {
                (0..32).into_par_iter().for_each(|i| {
                    let mut pattern = p.clone();
                    pattern.block_data.rotate_left(i % 5);
                    let b = behavior([0, 1, 2, 4][i % 4], [-0.2, 0.5, 0.9][i % 3]);
                    compare(&cl, &s, &pattern, b);
                })
            });
    }

    #[test]
    fn shared_cpu_paths() {
        let Some(mut cl) = device() else { return };
        let b = behavior(0, 0.9);
        let mut s = schematic(17, 4, 5, 7);
        let mut p = schematic(4, 4, 4, 7);
        compare(&cl, &s, &p, b); // uniform box sum
        compare(&cl, &s, &p, behavior(2, 0.9)); // no air probes
        p.block_data[0] = 2;
        s.block_data[0] = 2;
        s.block_data.truncate(100);
        same(&search(s.clone(), &p, b), &cl.search(&s, &p, b).unwrap());
        let mut wide = schematic(5, 1, 1, 65535);
        wide.block_data[0] = 65534;
        compare(&cl, &wide, &wide, b); // u32
        cl.device.max_alloc = 1;
        compare(&cl, &p, &p, b); // oversized buffer
        assert!(cl.pool.get_mut().unwrap().is_empty());
    }

    #[test]
    fn block_entities_and_entities() {
        let Some(cl) = device() else { return };
        let mut s = schematic(16, 2, 2, 4);
        let mut p = schematic(2, 1, 1, 4);
        let mut d = nbt::CompoundTag::new();
        d.insert_str("CustomName", "target");
        p.block_entities.push(schemsearch_files::BlockEntity {
            id: "minecraft:chest".into(),
            pos: [0, 0, 0],
            data: d.clone(),
        });
        s.block_entities.push(schemsearch_files::BlockEntity {
            id: "minecraft:chest".into(),
            pos: [5, 1, 1],
            data: d.clone(),
        });
        p.entities = Some(vec![schemsearch_files::Entity {
            id: "minecraft:armor_stand".into(),
            pos: [0.5, 0.0, 0.5],
            data: d.clone(),
        }]);
        s.entities = Some(vec![schemsearch_files::Entity {
            id: "minecraft:armor_stand".into(),
            pos: [5.5, 1.0, 1.5],
            data: d,
        }]);
        for ignore_be in [false, true] {
            for ignore_ent in [false, true] {
                let mut b = behavior(0, 0.9);
                b.ignore_block_entities = ignore_be;
                b.ignore_entities = ignore_ent;
                compare(&cl, &s, &p, b);
            }
        }
    }
}
