// HC-STM-06/08: duplicate case values and an oversized case range.
U0 F(I64i x) {
    switch (x) {
        case 1:
        case 1:
    }
    switch (x) {
        case 0...0x10001:
    }
}
