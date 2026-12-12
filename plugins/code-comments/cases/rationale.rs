fn within_budget(used: usize, limit: usize) -> bool {
    // Equality is allowed because the limit is inclusive.
    used <= limit
}
