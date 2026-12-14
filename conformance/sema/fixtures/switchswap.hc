// HC-STM-07: reversed range bounds are swapped (5...1 is 1...5); the
// explicit case 3 then duplicates.
U0 f(I64i x) {
    switch (x) {
        case 5...1:
        case 3:
    }
}
