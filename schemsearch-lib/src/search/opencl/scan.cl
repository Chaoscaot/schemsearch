// Each work item handles four adjacent x origins. Preparation pads the
// input for vector loads at the last voxel. Only valid lanes write output.
// uint2 probes preserve the full offset and code, including u16 targets.
#define SCAN(name, code, space)                                               \
__kernel void name(__global const code *data, space const uint2 *probes,      \
                   uint w, uint l, uint nx, uint nz, uint n, uint limit,     \
                   uint eq, __global uint *out) {                            \
    uint id = get_global_id(0), stride = (nx + 3) / 4;                       \
    uint row = id / stride, x = (id % stride) * 4;                           \
    uint base = x + w * (row % nz + l * (row / nz));                        \
    uint4 miss = 0;                                                          \
    for (uint i = 0; i < n; ++i) {                                           \
        uint2 probe = probes[i];                                             \
        uint4 v = convert_uint4(vload4(0, data + base + probe.x));           \
        /* OpenCL vector comparisons return -1 for true. */                  \
        miss -= as_uint4(eq ? (v == probe.y) : (v != probe.y));              \
        if ((i & 3) == 3 && all(miss >= limit)) break;                       \
    }                                                                        \
    for (uint j = 0; j < 4 && x + j < nx; ++j)                               \
        out[row * nx + x + j] = miss[j];                                     \
}

SCAN(bytes_const, uchar, __constant)
SCAN(bytes_global, uchar, __global)
SCAN(words_const, ushort, __constant)
SCAN(words_global, ushort, __global)
