use crate::types::IndicatorError;

/// Validates the inputs against the Info struct.
///
/// # Arguments
///
/// * `inputs` - A slice of vectors containing the input data.
/// * `info` - The `Info` struct containing the expected inputs.
/// * `min_data_length` - The minimum data length required.
///
/// # Returns
///
/// `true` if the inputs are valid, `false` otherwise.
//#[inline(always)]
pub(crate) fn validate_inputs(
    inputs: &[&[f64]],
    min_data_length: usize,
) -> Result<(), IndicatorError> {
    let first_len = inputs[0].len();
    if first_len < min_data_length {
        return Err(IndicatorError::NotEnoughData);
    }

    for input in inputs.iter().skip(1) {
        if input.len() != first_len {
            return Err(IndicatorError::InvalidInputs);
        }
    }
    Ok(())
}
/// Validates the options against the Info struct.
///
/// # Arguments
///
/// * `options` - A slice of f64 containing the options.
/// * `info` - The `Info` struct containing the expected options.
///
/// # Returns
///
/// `true` if the options are valid, `false` otherwise.
pub(crate) fn validate_options(options: &[f64]) -> Result<(), IndicatorError> {
    for &option in options.iter() {
        if option < 1.0 {
            return Err(IndicatorError::InvalidOptions);
        }
    }
    Ok(())
}

/// Validates the options of the indicators whose warm-up needs periods of at least two bars.
///
/// # Arguments
///
/// * `options` - The periods of the indicator.
///
/// # Returns
///
/// `InvalidOptions` if any period is shorter than two bars.
pub(crate) fn validate_periods_from_two<const OPTIONS_WIDTH: usize>(
    options: &[f64; OPTIONS_WIDTH],
) -> Result<(), IndicatorError> {
    if options.iter().any(|&period| period < 2.0) {
        return Err(IndicatorError::InvalidOptions);
    }
    Ok(())
}
