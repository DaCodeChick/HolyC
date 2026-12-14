// HC-STM-06: case labels are constants, ranges, or bare cases that
// continue from the previous value plus one. A bare case landing on
// an explicit value is a duplicate (HC-STM-07).
U0 f(I64i x) {
    switch (x) {
        case 1:
        case:
        case 3:
    }
    switch (x) {
        case 5:
        case 5:
    }
}
