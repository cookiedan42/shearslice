#![allow(clippy::unwrap_used)]

use bytes::Bytes;
use shearslice_core::{Layer, VoxelLayer};
use shearslice_wasm::{LazyVoxelData, VoxelData};
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

const LAYER_JSON: &str = include_str!("../../data/30/layer.json");
const BIN: &[u8] = include_bytes!("../../data/30/variables/0/0/bundles/0/0-0-0.bin");
const BIN_PATH: &str = "variables/0/0/bundles/0/0-0-0.bin";

/// JS fetch function serving `BIN` at `BIN_PATH`, `null` elsewhere; counts invocations.
fn fetch_fn(calls: &Rc<Cell<usize>>) -> js_sys::Function {
    let calls = Rc::clone(calls);
    let closure = Closure::<dyn Fn(String) -> JsValue>::new(move |path: String| {
        calls.set(calls.get() + 1);
        let value = if path == BIN_PATH {
            js_sys::Uint8Array::from(BIN).into()
        } else {
            JsValue::NULL
        };
        js_sys::Promise::resolve(&value).into()
    });
    let f: js_sys::Function = closure.as_ref().clone().unchecked_into();
    closure.forget(); // test-only: keep the callback alive for the whole run
    f
}

fn lazy(calls: &Rc<Cell<usize>>) -> LazyVoxelData {
    LazyVoxelData::new(LAYER_JSON, 0, fetch_fn(calls))
}

/// Fully loaded `VoxelData`, the ground truth for the PNG methods.
fn eager() -> VoxelData {
    let values = js_sys::Array::new();
    values.push(&js_sys::Uint8Array::from(BIN));
    VoxelData::make_layer(LAYER_JSON, values, 0)
}

/// A handful of in-extent points taken from the layer's own dimension values.
fn sample_points() -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let layer = Layer::from_str(LAYER_JSON);
    let dims = layer.volumes()[0].dimensions();
    let (xv, yv, zv) = (dims[0].values(), dims[1].values(), dims[2].values());
    let idx = |len: usize| [0, len / 3, len / 2, len - 1];
    let mut pts = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..4 {
        pts.0.push(xv[idx(xv.len())[i]]);
        pts.1.push(yv[idx(yv.len())[i]]);
        pts.2.push(zv[idx(zv.len())[i]]);
    }
    pts
}

fn xyz(xs: &[f32], ys: &[f32], zs: &[f32]) -> Vec<shearslice_wasm::PointXyz> {
    (0..xs.len())
        .map(|i| shearslice_wasm::PointXyz::new(xs[i], ys[i], zs[i]))
        .collect()
}

/// Ground truth from core directly, bypassing the JS callback.
fn expected(xs: &[f32], ys: &[f32], zs: &[f32]) -> Vec<f32> {
    let layer = VoxelLayer::from_layer_json(LAYER_JSON);
    // Heap copy: core reads the bin with `bytemuck`, which needs aligned bytes, and
    // `include_bytes!` data is only 1-aligned.
    layer.insert_node(0, (0, 0, 0), Bytes::from(BIN.to_vec()));
    (0..xs.len())
        .map(|i| {
            layer
                .query_geometry_cached(xs[i], ys[i], zs[i], 0)
                .unwrap()
                .unwrap_or(f32::NAN)
        })
        .collect()
}

async fn point(q: &LazyVoxelData, x: f32, y: f32, z: f32) -> Result<f32, JsValue> {
    let v = JsFuture::from(q.query_geometry(x, y, z, 0)).await?;
    Ok(v.as_f64().unwrap() as f32)
}

async fn png(p: js_sys::Promise) -> Result<Vec<u8>, JsValue> {
    Ok(js_sys::Uint8Array::new(&JsFuture::from(p).await?).to_vec())
}

fn same(a: f32, b: f32) -> bool {
    a.to_bits() == b.to_bits() || a == b
}

#[wasm_bindgen_test]
async fn query_geometry_matches_core_and_fetches_each_bin_once() {
    let calls = Rc::new(Cell::new(0));
    let q = lazy(&calls);
    let (xs, ys, zs) = sample_points();
    let want = expected(&xs, &ys, &zs);
    assert_eq!(calls.get(), 0, "construction must not fetch");

    for _ in 0..2 {
        for i in 0..xs.len() {
            let got = point(&q, xs[i], ys[i], zs[i]).await.unwrap();
            assert!(same(got, want[i]), "point {i}: got {got}, want {}", want[i]);
        }
    }
    assert_eq!(calls.get(), 1);
}

#[wasm_bindgen_test]
async fn png_methods_match_eager_voxel_data() {
    let calls = Rc::new(Cell::new(0));
    let q = lazy(&calls);
    let eager = eager();

    assert_eq!(png(q.query_plane(0)).await.unwrap(), eager.query_plane(0).to_vec());

    let dims = Layer::from_str(LAYER_JSON).volumes()[0].dimensions().iter().map(|d| d.size()).collect::<Vec<_>>();
    let offsets: Vec<u16> = (0..dims[0] * dims[1]).map(|i| (i % 3) as u16).collect();
    assert_eq!(
        png(q.query_arr16(offsets.clone(), 1)).await.unwrap(),
        eager.query_arr16(&offsets, 1).to_vec()
    );

    let (xs, ys, zs) = sample_points();
    assert_eq!(
        png(q.query_arr_geometry(xyz(&xs, &ys, &zs), 0)).await.unwrap(),
        eager.query_arr_geometry(xyz(&xs, &ys, &zs), 0).to_vec()
    );
}

#[wasm_bindgen_test]
async fn clear_forces_refetch() {
    let calls = Rc::new(Cell::new(0));
    let q = lazy(&calls);
    let (xs, ys, zs) = sample_points();

    point(&q, xs[0], ys[0], zs[0]).await.unwrap();
    assert_eq!(calls.get(), 1);
    q.clear();
    point(&q, xs[0], ys[0], zs[0]).await.unwrap();
    assert_eq!(calls.get(), 2);
}

#[wasm_bindgen_test]
async fn out_of_extent_point_is_nan_without_fetching() {
    let calls = Rc::new(Cell::new(0));
    let q = lazy(&calls);
    assert!(point(&q, f32::MAX, f32::MAX, f32::MAX).await.unwrap().is_nan());
    assert_eq!(calls.get(), 0);
}

#[wasm_bindgen_test]
async fn missing_bin_rejects() {
    let f = js_sys::Function::new_with_args("p", "return Promise.resolve(null);");
    let q = LazyVoxelData::new(LAYER_JSON, 0, f);
    let (xs, ys, zs) = sample_points();
    let err = point(&q, xs[0], ys[0], zs[0]).await.unwrap_err();
    assert!(err.as_string().unwrap().contains("not found"), "{err:?}");
}

#[wasm_bindgen_test]
async fn fetch_failure_rejects_with_message() {
    let f = js_sys::Function::new_with_args("p", "return Promise.reject(new Error('auth expired'));");
    let q = LazyVoxelData::new(LAYER_JSON, 0, f);
    let err = png(q.query_plane(0)).await.unwrap_err();
    assert!(err.as_string().unwrap().contains("auth expired"), "{err:?}");
}
