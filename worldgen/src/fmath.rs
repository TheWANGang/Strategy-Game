//! Transcendental functions that give the same bits on every platform.
//!
//! `f32::sin`, `f64::exp` and friends call the platform's maths library (glibc natively, a
//! Rust port in the browser), and those differ in the last bit. Generation amplifies a
//! last-bit difference into a different world, so the same seed made different worlds in the
//! browser and natively. Worldgen computes these functions with `libm` everywhere (the same
//! code the browser's standard library uses), so a seed means one world.
//!
//! `sqrt`, `abs`, `floor`, `powi` and the arithmetic operators are exact or lowered the same
//! way on every target and stay as they are.

/// `.dsin()` etc: the platform-independent versions of the std methods of the same name.
pub trait DetMath: Sized + Copy {
    fn dsin(self) -> Self;
    fn dcos(self) -> Self;
    fn dsin_cos(self) -> (Self, Self) {
        (self.dsin(), self.dcos())
    }
    fn dexp(self) -> Self;
    fn dln(self) -> Self;
    fn dlog2(self) -> Self;
    fn dpowf(self, e: Self) -> Self;
    fn datan2(self, x: Self) -> Self;
}

impl DetMath for f32 {
    fn dsin(self) -> Self {
        libm::sinf(self)
    }
    fn dcos(self) -> Self {
        libm::cosf(self)
    }
    fn dexp(self) -> Self {
        libm::expf(self)
    }
    fn dln(self) -> Self {
        libm::logf(self)
    }
    fn dlog2(self) -> Self {
        libm::log2f(self)
    }
    fn dpowf(self, e: Self) -> Self {
        libm::powf(self, e)
    }
    fn datan2(self, x: Self) -> Self {
        libm::atan2f(self, x)
    }
}

impl DetMath for f64 {
    fn dsin(self) -> Self {
        libm::sin(self)
    }
    fn dcos(self) -> Self {
        libm::cos(self)
    }
    fn dexp(self) -> Self {
        libm::exp(self)
    }
    fn dln(self) -> Self {
        libm::log(self)
    }
    fn dlog2(self) -> Self {
        libm::log2(self)
    }
    fn dpowf(self, e: Self) -> Self {
        libm::pow(self, e)
    }
    fn datan2(self, x: Self) -> Self {
        libm::atan2(self, x)
    }
}
