//! World file (`.pgw`) writer.

/// Six LF-terminated lines, 6 decimals: a, 0, 0, -e, c, f.
pub fn world_file(pixel_width: f64, pixel_height: f64, upper_left_centre: [f64; 2]) -> String {
    format!(
        "{pixel_width:.6}\n0.000000\n0.000000\n{:.6}\n{:.6}\n{:.6}\n",
        -pixel_height, upper_left_centre[0], upper_left_centre[1]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_file_lines_for_a_known_frame() {
        assert_eq!(
            world_file(0.002, 0.002, [100.001, 49.999]),
            "0.002000\n0.000000\n0.000000\n-0.002000\n100.001000\n49.999000\n"
        );
    }
}
