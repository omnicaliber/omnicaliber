fn cap(value: usize) -> usize {
    // The remote wire format reserves one byte for this value.
    value.min(255)
}
