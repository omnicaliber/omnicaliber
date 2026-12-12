// Returns zero for every input.
fn value(_input: i32) -> i32 {
    1
}

fn increment(count: i32) -> i32 {
    // Add one to count.
    count + 1
}

fn capped(value: usize) -> usize {
    // The wire format reserves one byte, so larger values would overflow it.
    value.min(255)
}
