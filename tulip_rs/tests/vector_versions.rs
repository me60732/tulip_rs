//! The vector versions have to give, lane by lane, what the scalar version gives, and the states
//! they return have to continue in the same way.

#![cfg(all(feature = "simd_assets", feature = "simd_options"))]

use std::array::from_fn;
use std::ops::Range;

use tulip_rs::indicator_types::{Indicator, IndicatorByOptions, TIndicatorState};
use tulip_rs::indicators::*;
use tulip_rs::types::IndicatorError;

const LANES: usize = 4;

/// The bars of one asset: high, low, close and volume.
struct Bars([Vec<f64>; 4]);

impl Bars {
    /// A reproducible random walk of `len` bars, without any movement in the bars of `flat`.
    fn walk(seed: u64, len: usize, flat: Range<usize>) -> Self {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut random = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut bars = [const { Vec::new() }; 4];
        let mut price = 50.0 + 100.0 * random();
        for i in 0..len {
            let (mut high, mut low) = (price, price);
            if !flat.contains(&i) {
                let open = price;
                price = (price + 4.0 * (random() - 0.5)).max(1.0);
                high = open.max(price) + random();
                low = (open.min(price) - random()).max(0.5);
            }
            for (field, value) in bars
                .iter_mut()
                .zip([high, low, price, 1.0 + 1e5 * random()])
            {
                field.push(value);
            }
        }
        Self(bars)
    }

    /// The inputs of the indicator `T` on the bars of `range`.
    fn inputs<T: Indicator<I, OP>, const I: usize, const OP: usize>(
        &self,
        range: Range<usize>,
    ) -> [&[f64]; I] {
        let [high, low, close, volume] = &self.0;
        from_fn(|i| match T::INFO.inputs[i] {
            "high" => &high[range.clone()],
            "low" => &low[range.clone()],
            "close" | "real" => &close[range.clone()],
            "volume" => &volume[range.clone()],
            other => panic!("unknown input {other}"),
        })
    }

    fn len(&self) -> usize {
        self.0[0].len()
    }
}

fn assert_close(expected: &[Vec<f64>], actual: &[Vec<f64>], what: &str) {
    assert_eq!(expected.len(), actual.len(), "{what}: number of outputs");
    for (line, (expected, actual)) in expected.iter().zip(actual).enumerate() {
        assert_eq!(
            expected.len(),
            actual.len(),
            "{what}: length of output {line}"
        );
        for (i, (e, a)) in expected.iter().zip(actual).enumerate() {
            assert!(
                (e - a).abs() <= 1e-7 * e.abs().max(1.0),
                "{what}: output {line} at {i} is {a} instead of {e}"
            );
        }
    }
}

/// Compares every asset alone, and continued from the state of the whole group, with the group.
fn check_assets<T: Indicator<I, OP>, const I: usize, const OP: usize>(
    assets: &[Bars; LANES],
    options: [f64; OP],
) {
    let optional = vec![true; T::INFO.optional_outputs.len()];
    let more = Bars::walk(99, 12, 0..0);
    let more = more.inputs::<T, I, OP>(0..12);

    let inputs: [[&[f64]; I]; LANES] =
        from_fn(|i| assets[i].inputs::<T, I, OP>(0..assets[i].len()));
    let (group, mut states) =
        T::indicator_by_assets::<LANES>(&from_fn(|i| &inputs[i]), &options, Some(&optional))
            .unwrap();
    assert_eq!((group.len(), states.len()), (LANES, LANES));
    for i in 0..LANES {
        let what = format!("{} {options:?}, asset {i}", T::INFO.name);
        let (alone, mut state) = T::indicator(&inputs[i], &options, Some(&optional)).unwrap();
        assert_close(&alone, &group[i], &what);
        assert_close(
            &state.batch_indicator(&more, Some(&optional)).unwrap(),
            &states[i].batch_indicator(&more, Some(&optional)).unwrap(),
            &format!("{what}, continued"),
        );
    }
}

/// Compares every set of options alone, and continued from the state of the whole group, with the
/// group.
fn check_options<T: IndicatorByOptions<I, OP>, const I: usize, const OP: usize>(
    bars: &Bars,
    options: [[f64; OP]; LANES],
) {
    let optional = vec![true; T::INFO.optional_outputs.len()];
    let more = Bars::walk(99, 12, 0..0);
    let more = more.inputs::<T, I, OP>(0..12);

    let inputs = bars.inputs::<T, I, OP>(0..bars.len());
    let (group, mut states) =
        T::indicator_by_options::<LANES>(&inputs, &from_fn(|i| &options[i]), Some(&optional))
            .unwrap();
    assert_eq!((group.len(), states.len()), (LANES, LANES));
    for i in 0..LANES {
        let what = format!("{} {:?}, lane {i} of {options:?}", T::INFO.name, options[i]);
        let (alone, mut state) = T::indicator(&inputs, &options[i], Some(&optional)).unwrap();
        assert_close(&alone, &group[i], &what);
        assert_close(
            &state.batch_indicator(&more, Some(&optional)).unwrap(),
            &states[i].batch_indicator(&more, Some(&optional)).unwrap(),
            &format!("{what}, continued"),
        );
    }
}

/// The whole series at once has to give what it gives in two pieces, cut at `cut`.
fn check_pieces<T: Indicator<I, OP>, const I: usize, const OP: usize>(
    bars: &Bars,
    options: [f64; OP],
    cut: usize,
) {
    let optional = vec![true; T::INFO.optional_outputs.len()];
    let whole = bars.inputs::<T, I, OP>(0..bars.len());
    let (whole, _) = T::indicator(&whole, &options, Some(&optional)).unwrap();

    let first = bars.inputs::<T, I, OP>(0..cut);
    let (mut pieces, mut state) = T::indicator(&first, &options, Some(&optional)).unwrap();
    let second = bars.inputs::<T, I, OP>(cut..bars.len());
    let second = state.batch_indicator(&second, Some(&optional)).unwrap();
    assert_eq!(
        pieces.len(),
        second.len(),
        "{}: number of outputs",
        T::INFO.name
    );
    for (line, more) in pieces.iter_mut().zip(second) {
        line.extend(more);
    }
    assert_close(
        &whole,
        &pieces,
        &format!("{} {options:?} cut at {cut}", T::INFO.name),
    );
}

fn four_assets(lengths: [usize; LANES], flat: Range<usize>) -> [Bars; LANES] {
    from_fn(|i| Bars::walk(i as u64 + 1, lengths[i], flat.clone()))
}

#[test]
fn assets_with_different_numbers_of_bars() {
    let assets = four_assets([109, 69, 78, 77], 0..0);
    check_assets::<fisher::Fisher, 2, 1>(&assets, [14.0]);
    check_assets::<stochrsi::StochRsi, 1, 1>(&assets, [14.0]);
}

#[test]
fn states_come_in_the_order_of_the_options() {
    let bars = Bars::walk(1, 60, 0..0);
    let options = [[20.0], [4.0], [18.0], [14.0]];
    check_options::<max::Max, 1, 1>(&bars, options);
    check_options::<min::Min, 1, 1>(&bars, options);
}

#[test]
fn money_flow_index_without_price_changes() {
    let assets = four_assets([100, 120, 110, 130], 30..80);
    check_assets::<mfi::Mfi, 4, 1>(&assets, [14.0]);
    for bars in &assets {
        check_options::<mfi::Mfi, 4, 1>(bars, [[14.0], [5.0], [9.0], [20.0]]);
    }
}

#[test]
fn mass_index_without_movement_at_the_start() {
    let assets = four_assets([132, 100, 110, 120], 0..60);
    check_assets::<mass::Mass, 2, 1>(&assets, [5.0]);
    check_options::<mass::Mass, 2, 1>(&assets[0], [[5.0], [1.0], [29.0], [26.0]]);
}

#[test]
fn period_of_one() {
    let assets = four_assets([40, 25, 31, 12], 0..0);
    check_assets::<max::Max, 1, 1>(&assets, [1.0]);
    check_assets::<min::Min, 1, 1>(&assets, [1.0]);
    check_assets::<donchianchannel::DonchianChannel, 2, 1>(&assets, [1.0]);
    check_assets::<ichimoku::Ichimoku, 3, 2>(&assets, [1.0, 3.0]);
    check_assets::<stoch::Stoch, 3, 3>(&assets, [1.0, 1.0, 1.0]);
    check_assets::<willr::Willr, 3, 1>(&assets, [1.0]);

    let bars = &assets[0];
    let options = [[1.0], [7.0], [1.0], [3.0]];
    check_options::<max::Max, 1, 1>(bars, options);
    check_options::<min::Min, 1, 1>(bars, options);
    check_options::<donchianchannel::DonchianChannel, 2, 1>(bars, options);
    check_options::<willr::Willr, 3, 1>(bars, options);
}

#[test]
fn chaikin_volatility_against_the_previous_bar() {
    let assets = four_assets([40, 25, 31, 12], 0..0);
    check_assets::<cvi::Cvi, 2, 1>(&assets, [1.0]);
    check_options::<cvi::Cvi, 2, 1>(&assets[0], [[1.0], [7.0], [1.0], [3.0]]);

    let inputs = assets[0].inputs::<cvi::Cvi, 2, 1>(0..40);
    let (outputs, _) = cvi::Cvi::indicator(&inputs, &[1.0], None).unwrap();
    let range: Vec<f64> = inputs[0]
        .iter()
        .zip(inputs[1])
        .map(|(h, l)| h - l)
        .collect();
    let change = range
        .windows(2)
        .map(|w| 100.0 * (w[1] - w[0]) / w[0])
        .collect();
    assert_close(&[change], &outputs, "cvi of period 1");
}

#[test]
fn fisher_transform_of_a_single_bar() {
    let assets = four_assets([40, 25, 31, 12], 0..0);
    check_assets::<fisher::Fisher, 2, 1>(&assets, [1.0]);
    check_options::<fisher::Fisher, 2, 1>(&assets[0], [[1.0], [7.0], [1.0], [3.0]]);

    // The only price of the window is its minimum, so the normalized price is -0.33.
    let inputs = assets[0].inputs::<fisher::Fisher, 2, 1>(0..1);
    let (outputs, _) = fisher::Fisher::indicator(&inputs, &[1.0], None).unwrap();
    let expected = 0.5 * (0.67_f64 / 1.33).ln();
    assert_close(&[vec![expected], vec![0.0]], &outputs, "fisher of period 1");
}

#[test]
fn zero_lag_average_with_a_lag_of_one_bar() {
    let assets = four_assets([40, 25, 31, 12], 0..0);
    for period in 1..=4 {
        let options = [period as f64];
        check_assets::<zlema::Zlema, 1, 1>(&assets, options);
        check_pieces::<zlema::Zlema, 1, 1>(&assets[0], options, 25);
    }
    check_options::<zlema::Zlema, 1, 1>(&assets[0], [[1.0], [2.0], [3.0], [4.0]]);
}

#[test]
fn optional_outputs_when_the_first_lane_has_the_minimum_of_bars() {
    let assets = four_assets([20, 40, 21, 30], 0..0);
    check_assets::<vidya::Vidya, 1, 3>(&assets, [5.0, 20.0, 0.2]);
    let options = [
        [5.0, 20.0, 0.2],
        [3.0, 9.0, 0.2],
        [5.0, 12.0, 0.4],
        [2.0, 6.0, 0.3],
    ];
    check_options::<vidya::Vidya, 1, 3>(&assets[0], options);
}

#[test]
fn optional_outputs_of_the_volume_oscillators() {
    let bars = Bars::walk(1, 60, 0..0);
    check_pieces::<vosc::Vosc, 1, 2>(&bars, [5.0, 10.0], 30);

    // With a period of 1 the short average is the volume force itself, from the second bar on. The
    // average of period 2 starts from that first value and is given from the third bar on.
    let assets = four_assets([40, 25, 31, 12], 0..0);
    let inputs = assets[0].inputs::<kvo::Kvo, 4, 2>(0..40);
    let [one, two] = [1.0, 2.0].map(|short| {
        check_assets::<kvo::Kvo, 4, 2>(&assets, [short, 5.0]);
        kvo::Kvo::indicator(&inputs, &[short, 5.0], Some(&[true, true]))
            .unwrap()
            .0
    });
    assert_eq!((one[1].len(), two[1].len()), (39, 38));
    let expected = one[1][0] + (one[1][1] - one[1][0]) * 2.0 / 3.0;
    assert_close(
        &[vec![expected]],
        &[vec![two[1][0]]],
        "first short average of period 2",
    );
}

/// Checks that every version rejects `options`; `valid` are options that they accept.
fn check_rejected<T: IndicatorByOptions<I, OP>, const I: usize, const OP: usize>(
    options: [f64; OP],
    valid: [f64; OP],
) {
    let assets = four_assets([60, 61, 62, 63], 0..0);
    let inputs: [[&[f64]; I]; LANES] = from_fn(|i| assets[i].inputs::<T, I, OP>(0..60 + i));
    let lanes = from_fn(|i| &inputs[i]);
    let optional = vec![true; T::INFO.optional_outputs.len()];
    let optional = Some(&optional[..]);
    let name = T::INFO.name;

    let error = T::indicator(&inputs[0], &options, optional).err();
    assert!(
        matches!(error, Some(IndicatorError::InvalidOptions)),
        "{name}"
    );
    let error = T::indicator_by_assets::<LANES>(&lanes, &options, optional).err();
    assert!(
        matches!(error, Some(IndicatorError::InvalidOptions)),
        "{name} by assets"
    );
    let mixed = [&valid, &options, &valid, &valid];
    let error = T::indicator_by_options::<LANES>(&inputs[0], &mixed, optional).err();
    assert!(
        matches!(error, Some(IndicatorError::InvalidOptions)),
        "{name} by options"
    );

    check_assets::<T, I, OP>(&assets, valid);
}

#[test]
fn periods_without_bars_for_the_warm_up_are_rejected() {
    check_rejected::<adxr::Adxr, 3, 1>([1.0], [2.0]);
    check_rejected::<cci::Cci, 3, 1>([1.0], [2.0]);
    check_rejected::<dema::Dema, 1, 1>([1.0], [2.0]);
    check_rejected::<tema::Tema, 1, 1>([1.0], [2.0]);
    check_rejected::<trima::Trima, 1, 1>([1.0], [2.0]);
    check_rejected::<trix::Trix, 1, 1>([1.0], [2.0]);
    check_rejected::<trvi::Trvi, 3, 1>([1.0], [2.0]);
    check_rejected::<macd::Macd, 1, 3>([3.0, 8.0, 1.0], [3.0, 8.0, 2.0]);
}

#[test]
fn true_range_volatility_with_too_few_bars() {
    let bars = Bars::walk(1, 27, 0..0);
    let inputs = bars.inputs::<trvi::Trvi, 3, 1>(0..27);
    let error = trvi::Trvi::indicator(&inputs, &[14.0], None).err();
    assert!(matches!(error, Some(IndicatorError::NotEnoughData)));
}
