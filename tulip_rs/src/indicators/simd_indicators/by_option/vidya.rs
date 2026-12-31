//use crate::common::validate_inputs;
use crate::common_simd::options::{validate_inputs, validate_options};
use crate::indicators::simd_indicators::road_train::{Asset, Driver, PrimeMover};
use crate::indicators::simd_indicators::vidya_simd::{SimdState, TSimdState, TState};
use crate::indicators::stddev::StdDev;
use crate::indicators::vidya::{
    validate_options as vo, Indicator, IndicatorState, State, Vidya, INPUTS, OPTIONS,
};
use crate::types::{IndicatorError, Warm};
use std::simd::Simd;

/// SIMD driver for the Variable Index Dynamic Average (VIDYA) indicator, processing `N` option-set lanes per scheduling epoch.
struct VidyaDriver {
    want_optional_outputs: (bool, bool, bool, bool, bool),
}

impl Driver<State<Warm>, (usize, usize)> for VidyaDriver {
    /// Processes one epoch of output bars for `N` option-set lanes simultaneously using SIMD.
    fn next_run<const N: usize>(
        &mut self,
        inputs: Vec<Vec<&[f64]>>,
        mut outputs: Vec<Vec<&mut [f64]>>,
        mut states: Vec<&mut State<Warm>>,
        options: Vec<Option<&(usize, usize)>>,
    ) {
        let len = outputs[0][0].len();

        let mut state = SimdState::from_states(&mut states);

        let mut i = [0usize; N];
        let mut short = [0usize; N];
        for (lane, option) in options.iter().enumerate() {
            if let Some(&(short_period, long_period)) = option {
                short[lane] = long_period - short_period;
                i[lane] = long_period;
            }
        }

        let (has_optional, want_short_sma, want_long_sma, want_short_sd, want_long_sd) =
            self.want_optional_outputs;
        // Pre-compute pointers for maximum efficiency
        let input_ptrs = crate::extract_input_ptrs!(inputs, N, input_ptrs);
        let (
            vidya_line_ptr,
            short_sma_line_ptr,
            long_sma_line_ptr,
            short_sd_line_ptr,
            long_sd_line_ptr,
        ) = crate::extract_output_ptrs!(
            outputs,
            N,
            vidya_line_ptr,
            short_sma_line_ptr,
            long_sma_line_ptr,
            short_sd_line_ptr,
            long_sd_line_ptr
        );

        // Optimized main loop with minimal overhead
        for j in 0..len {
            let long_value = crate::extract_simd_inputs_at_index!(j, N, long @ input_ptrs);

            let (value, short_value) = crate::extract_simd_at_indices_array!(N, input_ptrs,
                value @ i,
                short_value @ short
            );

            let (vidya, short_sma, long_sma, short_sd, long_sd) =
                state.calc((value, short_value, long_value));

            // Direct SIMD store if possible, otherwise individual stores
            crate::write_simd_at_indices!(N, j,
                vidya_line_ptr => vidya
            );

            if has_optional {
                crate::store_simd_optional_outputs!(j, N,
                    want_short_sma, short_sma_line_ptr => short_sma,
                    want_long_sma, long_sma_line_ptr => long_sma,
                    want_short_sd, short_sd_line_ptr => short_sd,
                    want_long_sd, long_sd_line_ptr => long_sd
                );
            }

            for (i, short) in i.iter_mut().zip(short.iter_mut()) {
                *i += 1;
                *short += 1;
            }
        }

        // Update states efficiently
        state.write_states(&mut states);
    }
}

/// Calculates the Variable Index Dynamic Average (VIDYA) for one shared asset across `N` different
/// option sets simultaneously using SIMD parallelism.
///
/// Uses the [`PrimeMover`] scheduler to batch option sets into SIMD-width groups.
///
/// # Arguments
/// * `inputs` - Shared input data: `inputs[0]` is `&[f64]` containing `real` (price series).
/// * `options` - An array of `N` option sets; `options[i]` is `&[f64; OPTIONS]` containing
///   `[short_period, long_period, alpha]` for option set `i`.
/// * `optional_outputs` - Optional slice controlling extra output series;
///   index 0 enables `short_sma`, index 1 enables `long_sma`, index 2 enables `short_sdtdev`,
///   index 3 enables `long_sdtdev`.
///
/// # Returns
/// `Ok((outputs, states))` where `outputs[i][0]` is `vidya`, `outputs[i][1]` is `short_sma`
/// (empty unless requested), `outputs[i][2]` is `long_sma` (empty unless requested),
/// `outputs[i][3]` is `short_sdtdev` (empty unless requested), and `outputs[i][4]` is
/// `long_sdtdev` (empty unless requested) for option set `i`,
/// and `states[i]` is the final [`IndicatorState`] for option set `i`.
/// Returns `Err(IndicatorError)` if any input slice is too short or any option set is invalid.
pub(crate) fn indicator_by_options<const N: usize>(
    inputs: &[&[f64]; INPUTS],
    options: &[&[f64; OPTIONS]; N],
    optional_outputs: Option<&[bool]>,
) -> Result<(Vec<Vec<Vec<f64>>>, Vec<IndicatorState>), IndicatorError> {
    validate_inputs::<OPTIONS>(inputs, options, Vidya::min_data)?;
    validate_options(options, Some(vo))?;
    let params: [(usize, usize); N] =
        std::array::from_fn(|i| (options[i][0] as usize, options[i][1] as usize));

    let mut output_buffers = Vec::with_capacity(N);

    let mut road_train = PrimeMover::<N, State<Warm>, (usize, usize)>::new();
    let mut want_optional_outputs = (false, false, false, false, false);

    for (i, &option) in options.iter().enumerate() {
        let len = inputs[0].len();
        let capacity = Vidya::output_length(len, option);
        let short_period = option[0] as usize;
        let long_period = option[1] as usize;
        let alpha = option[2];

        let (
            mut vidya_line,
            mut short_sma_line,
            mut long_sma_line,
            mut short_sd_line,
            mut long_sd_line,
        );
        {
            let short_capacity = StdDev::output_length(len, &[option[0]]);
            let long_capacity = StdDev::output_length(len, &[option[1]]);
            vidya_line = crate::uninit_vec!(f64, capacity);
            (short_sma_line, long_sma_line, short_sd_line, long_sd_line) = crate::init_optional_outputs_eff!(
                optional_outputs, &[false, false, false, false],
                short_sma_line: short_capacity,
                long_sma_line: long_capacity,
                short_sd_line: short_capacity,
                long_sd_line: long_capacity
            );
        }

        let state = State::init_state(
            short_period,
            long_period,
            inputs[0],
            alpha,
            &mut vidya_line,
            (
                &mut short_sma_line,
                &mut long_sma_line,
                &mut short_sd_line,
                &mut long_sd_line,
            ),
        );

        let asset_inputs = vec![inputs[0]];
        let mut starts = [1; 5];
        (starts[1], starts[2], starts[3], starts[4]) = crate::slice_outputs_start!(
            capacity - 1,
            short_sma_line,
            long_sma_line,
            short_sd_line,
            long_sd_line
        ); //capacity - 1 because vidya_line recieve 1 output bar in init_state

        // With the minimum number of bars the long lines are empty, so one lane is not enough to
        // tell which outputs were requested.
        let want =
            crate::calc_want_flags!(short_sma_line, long_sma_line, short_sd_line, long_sd_line);
        want_optional_outputs.0 |= want.0;
        want_optional_outputs.1 |= want.1;
        want_optional_outputs.2 |= want.2;
        want_optional_outputs.3 |= want.3;
        want_optional_outputs.4 |= want.4;
        let mut output_buffer = vec![
            vidya_line,
            short_sma_line,
            long_sma_line,
            short_sd_line,
            long_sd_line,
        ];
        //let adosc_len = output_buffer[0].len();
        let mut asset_outputs = Vec::with_capacity(output_buffer.len());

        for j in 0..output_buffer.len() {
            unsafe {
                //let slice_len = output_buffer.len() - starts[j];
                // Get a mutable reference to the output buffer for this asset
                let output_buffer = &mut output_buffer[j];
                asset_outputs.push(std::slice::from_raw_parts_mut(
                    output_buffer.as_mut_ptr().add(starts[j]), //slice from
                    output_buffer.len() - starts[j],           // slice to
                ));
            }
        }
        road_train.add_asset(Asset::new(
            asset_inputs,
            asset_outputs,
            i,
            long_period,
            long_period,
            state,
            Some(&params[i]),
        ));
        output_buffers.push(output_buffer);
    }
    let mut driver = VidyaDriver {
        want_optional_outputs,
    };
    let states_vec = road_train.drive(&mut driver);

    let mut states = Vec::with_capacity(N);
    for (state, param) in states_vec.into_iter().zip(params.into_iter()) {
        states.push(IndicatorState::new(inputs[0], state, (param.0, param.1)));
    }
    Ok((output_buffers, states))
}
