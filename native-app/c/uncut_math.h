/* Forced into every C file of the workspace. The C library's maths differ in the last bit from
   system to system, so C code calls the functions of the uncut-maths crate in its place. */
#ifndef UNCUT_MATH_H
#define UNCUT_MATH_H
#ifndef __ASSEMBLER__

/* Linux's headers settle at the first of them what they offer. C files that ask for all of it, as
   SQLite does, come too late after the one below. */
#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE
#endif

/* First, so that the system's own headers never see the new names. */
#include <math.h>

#define sin uncut_sin
#define cos uncut_cos
#define tan uncut_tan
#define asin uncut_asin
#define acos uncut_acos
#define atan uncut_atan
#define atan2 uncut_atan2
#define sinh uncut_sinh
#define cosh uncut_cosh
#define tanh uncut_tanh
#define asinh uncut_asinh
#define acosh uncut_acosh
#define atanh uncut_atanh
#define exp uncut_exp
#define expm1 uncut_expm1
#define log uncut_log
#define log1p uncut_log1p
#define log2 uncut_log2
#define log10 uncut_log10
#define pow uncut_pow
#define cbrt uncut_cbrt
#define hypot uncut_hypot

double uncut_sin(double);
double uncut_cos(double);
double uncut_tan(double);
double uncut_asin(double);
double uncut_acos(double);
double uncut_atan(double);
double uncut_atan2(double, double);
double uncut_sinh(double);
double uncut_cosh(double);
double uncut_tanh(double);
double uncut_asinh(double);
double uncut_acosh(double);
double uncut_atanh(double);
double uncut_exp(double);
double uncut_expm1(double);
double uncut_log(double);
double uncut_log1p(double);
double uncut_log2(double);
double uncut_log10(double);
double uncut_pow(double, double);
double uncut_cbrt(double);
double uncut_hypot(double, double);

#endif
#endif
