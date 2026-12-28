//! RPC declarations use dictionary IDs assigned from canonical protocol names.
use super::{Binding, Endpoint, Error, Nat, Report};
use serde::Deserialize;

pub mod openapi;
pub use openapi::verify_projection;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Operation {
    service: Nat,
    verb: Nat,
    path: Nat,
    version: Nat,
}

impl Operation {
    fn fields(self) -> [Nat; 4] {
        [self.service, self.verb, self.path, self.version]
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rpc {
    binding: Endpoint,
    descriptor: Operation,
    endpoint_spec: Operation,
}

/// Preserve both descriptions. R32 decides whether the independently sourced
/// endpoint matches the declared operation, including service and version.
pub fn project(report: &Report) -> Result<Binding, Error> {
    // Numeric declarations remain readable for earlier offline inventories.
    // The publication boundary additionally requires verify_projection.
    if let Ok(rpc) = report.declaration::<Rpc>() {
        return Ok(rpc.binding.bind(report, rpc.descriptor.fields(), rpc.endpoint_spec.fields()));
    }
    openapi::project(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::fixture::{check, check_owners, declaration};
    use serde_json::json;

    #[test]
    fn annotation_is_directional_and_descriptor_match_is_exact() {
        for (direction, role) in [("send", 0), ("receive", 1)] {
            for mismatch in ["", "service", "verb", "path", "version"] {
                let spec = json!({"service":1,"verb":0,"path":1,"version":1});
                let mut actual = spec.clone();
                if !mismatch.is_empty() {
                    actual[mismatch] = json!(2);
                }
                let b = project(&declaration(json!({
                    "binding": {"instance":role,"endpoint":role,"attribute":role,
                                "operation":0,"direction":direction},
                    "descriptor":spec, "endpoint_spec":actual
                })))
                .unwrap();
                check_owners(&b);
                let mut rows = b.protocol;
                rows.push(b.annotation);
                check(&rows, "R29", &[role, 0, role], true);
                check(&rows, "R29", &[role, 0, 1 - role], false);
                check(&rows, "R32", &[role, 0, role], mismatch.is_empty());
            }
        }
    }
}
