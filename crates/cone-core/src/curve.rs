const POINTS: &[(f64, u8)] = &[(0.0, 40), (35.0, 40), (45.0, 55), (55.0, 80), (60.0, 100)];

pub fn duty_for_temperature(temperature_c: f64) -> u8 {
    if !temperature_c.is_finite() {
        return 100;
    }

    if temperature_c <= POINTS[0].0 {
        return POINTS[0].1;
    }

    for window in POINTS.windows(2) {
        let (low_temp, low_duty) = window[0];
        let (high_temp, high_duty) = window[1];
        if temperature_c <= high_temp {
            let fraction = (temperature_c - low_temp) / (high_temp - low_temp);
            return (low_duty as f64 + fraction * (high_duty - low_duty) as f64).round() as u8;
        }
    }
    100
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_and_interpolates_curve() {
        assert_eq!(duty_for_temperature(-10.0), 40);
        assert_eq!(duty_for_temperature(35.0), 40);
        assert_eq!(duty_for_temperature(40.0), 48);
        assert_eq!(duty_for_temperature(50.0), 68);
        assert_eq!(duty_for_temperature(60.0), 100);
        assert_eq!(duty_for_temperature(90.0), 100);
        assert_eq!(duty_for_temperature(f64::NAN), 100);
    }
}
