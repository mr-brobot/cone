use std::fmt::Display;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Celsius(f64);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fahrenheit(f64);

impl Display for Celsius {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:.2}C", self.0)
    }
}

impl Display for Fahrenheit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:.2}F", self.0)
    }
}

impl From<Fahrenheit> for Celsius {
    fn from(f: Fahrenheit) -> Self {
        Self((f.0 - 32.0) * 5.0 / 9.0)
    }
}

impl From<Celsius> for Fahrenheit {
    fn from(c: Celsius) -> Self {
        Self(c.0 * 9.0 / 5.0 + 32.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{Celsius, Fahrenheit};
    use rstest::rstest;

    #[rstest]
    #[case::freeze(Celsius(0.0), Fahrenheit(32.0))]
    #[case::boil(Celsius(100.0), Fahrenheit(212.0))]
    fn convert(#[case] c: Celsius, #[case] f: Fahrenheit) {
        assert_eq!(Fahrenheit::from(c), f);
        assert_eq!(Celsius::from(f), c);
    }
}
