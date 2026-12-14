// HC-STM-08: after clamping, the case span must satisfy
// 0 < hi-lo+1 <= 0xFFFF.
U0 f(I64i x) {
    switch (x) {
        case 0...0x10001:
    }
}
