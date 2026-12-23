//! A single, versioned, exclusive resource bound by the app (LLP 1231.000 D4).
use crate::{record::Record, Http};
use exact_engine_api::Reply;
use exact_linux_api::{Binding, Row};
use serde_json::{json, Value};

pub struct Local {
    record: Box<dyn Record>,
    schema: String,
    url: String,
    rows: Vec<Row>,
}

fn commit(record: &mut dyn Record, schema: &str, rows: &[Row]) -> Result<(), String> {
    let bytes = serde_json::to_vec(&json!({"format":1,"schema":schema,"rows":rows}));
    record.write(&bytes.map_err(|e| e.to_string())?)
}

impl Local {
    #[cfg(all(target_os = "linux", feature = "local"))]
    pub fn launch(app: &exact_linux_api::App) -> Result<Self, String> {
        let root = crate::desktop::data_dir(app)?;
        Self::open(&root, app.binding.clone().ok_or("missing Linux binding")?)
            .map_err(|e| format!("could not open {}: {e}", root.display()))
    }

    #[cfg(all(target_os = "linux", feature = "local"))]
    pub fn open(dir: &std::path::Path, binding: Binding) -> Result<Self, String> {
        let entry = crate::record::database::Entry::open(dir, b"local-resource")?;
        Self::over(Box::new(entry), binding)
    }

    /// Serve the rows that `record` holds, or the seed when it holds none.
    pub fn over(mut record: Box<dyn Record>, binding: Binding) -> Result<Self, String> {
        let schema = binding.fingerprint();
        let Binding { url, mut rows, .. } = binding;
        let ids = |rows: &[Row]| rows.iter().map(|r| r.id).collect::<Vec<_>>();
        if let Some(bytes) = record.read()? {
            let data: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let saved: Vec<Row> =
                serde_json::from_value(data["rows"].clone()).map_err(|e| e.to_string())?;
            if data["format"] != 1 || data["schema"] != schema || ids(&saved) != ids(&rows) {
                return Err("incompatible local data, open with the previous application".into());
            }
            rows = saved;
        } else {
            commit(&mut *record, &schema, &rows)?;
        }
        Ok(Self {
            record,
            schema,
            url,
            rows,
        })
    }
}

fn response(status: u16, data: Value) -> Reply {
    Reply::Response {
        status,
        headers: vec![("content-type".into(), "application/json".into())],
        body: data.to_string().into_bytes(),
    }
}

impl Http for Local {
    fn fetch(&mut self, method: &str, url: &str, body: &[u8]) -> Reply {
        if method == "GET" && url == self.url {
            return response(200, json!(self.rows));
        }
        let Some(index) = self
            .rows
            .iter()
            .position(|r| url == format!("{}/{}", self.url, r.id))
        else {
            return response(404, Value::Null);
        };
        match method {
            "GET" => {}
            "PATCH" => {
                let Ok(edit) = serde_json::from_slice::<Value>(body) else {
                    return response(400, Value::Null);
                };
                let Some(title) = edit["title"].as_str() else {
                    return response(400, Value::Null);
                };
                if edit["id"].as_str() != url.rsplit('/').next()
                    || edit.as_object().is_none_or(|o| o.len() != 2)
                    || title.contains(['\0', '\r', '\n'])
                {
                    return response(400, Value::Null);
                }
                let mut next = self.rows.clone();
                next[index].title = title.into();
                if commit(&mut *self.record, &self.schema, &next).is_err() {
                    return response(507, Value::Null);
                }
                self.rows = next;
            }
            _ => return response(405, Value::Null),
        }
        response(200, json!(self.rows[index]))
    }
}
