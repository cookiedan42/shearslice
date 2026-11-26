use crate::geom::{PointXy, PointXyz};
use crate::store::JsFnStore;
use crate::voxeldata::render_png;
use shearslice_core::{Layer, VoxelLayer};
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::future_to_promise;

/// Like `VoxelData`, but bins are fetched on demand through a JS function and kept in
/// memory, so nothing needs to be downloaded up front and no `IndexedDB` is used.
///
/// Fetched nodes stay resident until [`LazyVoxelData::clear`] is called.
/// Two calls in flight at once that need the same unloaded node may each fetch it;
/// calls awaited one after another never refetch.
#[wasm_bindgen]
pub struct LazyVoxelData {
    layer: Rc<VoxelLayer>,
    layer_id: usize,
}

fn js_err(e: &impl ToString) -> JsValue {
    JsValue::from_str(&e.to_string())
}

#[wasm_bindgen]
impl LazyVoxelData {
    /// `fetch` is `(path: string) => Promise<ArrayBuffer | Uint8Array | null>`, called with
    /// the bin's path relative to the layer root (JS adds the base URL and any auth).
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new(layer_json: &str, layer_id: usize, fetch: js_sys::Function) -> Self {
        let layer = VoxelLayer::new(Layer::from_str(layer_json), Arc::new(JsFnStore::new(fetch)));
        Self {
            layer: Rc::new(layer),
            layer_id,
        }
    }

    /// Get the extent of the layer in projected coordinates
    #[must_use]
    pub fn get_corners(&self) -> Vec<f64> {
        let e = self.layer.layer().extent();
        vec![e.xmin(), e.xmax(), e.ymin(), e.ymax(), e.zmin(), e.zmax()]
    }

    /// Get all the x,y coordinates of the data
    #[must_use]
    pub fn get_xy(&self) -> Vec<PointXy> {
        self.layer
            .get_xy()
            .into_iter()
            .map(|(x, y)| PointXy { x, y })
            .collect()
    }

    /// Drop every fetched node, freeing its memory. Later queries refetch.
    pub fn clear(&self) {
        self.layer.clear_bins();
    }

    /// Resolves to a PNG (`Uint8Array`) of z index plane `z` (clamped).
    /// Rejects if any needed bin can't be fetched.
    pub fn query_plane(&self, z: i32) -> js_sys::Promise {
        let layer = Rc::clone(&self.layer);
        let layer_id = self.layer_id;
        future_to_promise(async move {
            let data = layer.query_plane(z, layer_id).await.map_err(|e| js_err(&e))?;
            Ok(render_png(&layer, &data).into())
        })
    }

    /// Resolves to a PNG (`Uint8Array`) for per-cell z offsets `arr16`, laid out as the
    /// volume's flattened x,y plane, relative to plane `z`.
    /// Rejects if any needed bin can't be fetched.
    pub fn query_arr16(&self, arr16: Vec<u16>, z: i32) -> js_sys::Promise {
        let layer = Rc::clone(&self.layer);
        let layer_id = self.layer_id;
        future_to_promise(async move {
            let arr: Vec<usize> = arr16.into_iter().map(usize::from).collect();
            let data = layer.query_arr(&arr, z, layer_id).await.map_err(|e| js_err(&e))?;
            Ok(render_png(&layer, &data).into())
        })
    }

    /// Resolves to a PNG (`Uint8Array`) of the values at the given x,y,z coordinates.
    /// Rejects if any needed bin can't be fetched.
    pub fn query_arr_geometry(&self, arr: Vec<PointXyz>, layer_id: usize) -> js_sys::Promise {
        let layer = Rc::clone(&self.layer);
        future_to_promise(async move {
            let mut data = Vec::with_capacity(arr.len());
            for p in &arr {
                data.push(
                    layer
                        .query_geometry(p.x, p.y, p.z, layer_id)
                        .await
                        .map_err(|e| js_err(&e))?,
                );
            }
            Ok(render_png(&layer, &data).into())
        })
    }

    /// Resolves to the raw value at the nearest voxel, or `NaN` if the coordinate is out
    /// of extent or holds the variable's no-data value.
    /// Rejects if the needed bin can't be fetched.
    pub fn query_geometry(&self, x: f32, y: f32, z: f32, layer_id: usize) -> js_sys::Promise {
        let layer = Rc::clone(&self.layer);
        future_to_promise(async move {
            let v = layer
                .query_geometry(x, y, z, layer_id)
                .await
                .map_err(|e| js_err(&e))?;
            Ok(JsValue::from_f64(f64::from(v.unwrap_or(f32::NAN))))
        })
    }
}
