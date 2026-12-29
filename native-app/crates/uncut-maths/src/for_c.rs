//! The functions behind `c/uncut_math.h`: C code gets the numbers that Rust code gets.

macro_rules! of_one {
    ($($name:ident => $function:ident),* $(,)?) => {$(
        // SAFETY: the name is ours alone, and the C side declares the same arguments.
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: f64) -> f64 {
            libm::$function(x)
        }
    )*};
}

macro_rules! of_two {
    ($($name:ident => $function:ident),* $(,)?) => {$(
        // SAFETY: the name is ours alone, and the C side declares the same arguments.
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: f64, y: f64) -> f64 {
            libm::$function(x, y)
        }
    )*};
}

of_one! {
    uncut_sin => sin,
    uncut_cos => cos,
    uncut_tan => tan,
    uncut_asin => asin,
    uncut_acos => acos,
    uncut_atan => atan,
    uncut_sinh => sinh,
    uncut_cosh => cosh,
    uncut_tanh => tanh,
    uncut_asinh => asinh,
    uncut_acosh => acosh,
    uncut_atanh => atanh,
    uncut_exp => exp,
    uncut_expm1 => expm1,
    uncut_log => log,
    uncut_log1p => log1p,
    uncut_log2 => log2,
    uncut_log10 => log10,
    uncut_cbrt => cbrt,
}

of_two! {
    uncut_atan2 => atan2,
    uncut_pow => pow,
    uncut_hypot => hypot,
}
