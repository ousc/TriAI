//! IPC operation identities are allocated from (channel, code, interface,
//! version) in a namespace distinct from RPC. A display name is not a key.
use super::{Binding, Endpoint, Error, Nat, Report};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    channel: Nat,
    code: Nat,
    interface: Nat,
    version: Nat,
}

impl Message {
    fn fields(self) -> [Nat; 4] {
        [self.channel, self.code, self.interface, self.version]
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ipc {
    binding: Endpoint,
    channel_spec: Message,
    endpoint_spec: Message,
}

pub fn project(report: &Report) -> Result<Binding, Error> {
    let ipc: Ipc = report.declaration()?;
    Ok(ipc.binding.bind(
        report,
        ipc.channel_spec.fields(),
        ipc.endpoint_spec.fields(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::fixture::{check, check_owners, declaration};
    use serde_json::json;

    #[test]
    fn process_pair_requires_channel_code_and_opposite_directions() {
        for (channel, code, role, expected) in [
            (1, 1, "receive", true),
            (0, 1, "receive", false),
            (1, 0, "receive", false),
            (1, 1, "send", false),
        ] {
            let mut rows = vec![
                (
                    "route".into(),
                    vec![1.into(), 0.into(), 0.into(), 1.into(), 0.into()],
                ),
                ("gateValue".into(), vec![0.into(), 0.into(), 1.into()]),
                ("inDeployment".into(), vec![0.into(), 1.into()]),
                ("emits".into(), vec![0.into(), 0.into()]),
                ("accepts".into(), vec![1.into(), 0.into()]),
            ];
            for (id, direction, ch, msg) in [(0, "send", 1, 1), (1, role, channel, code)] {
                let b = project(&declaration(json!({
                    "binding":{"instance":id,"endpoint":id,"attribute":id,
                               "operation":0,"direction":direction},
                    "channel_spec":{"channel":1,"code":1,"interface":1,"version":1},
                    "endpoint_spec":{"channel":ch,"code":msg,"interface":1,"version":1}
                })))
                .unwrap();
                check_owners(&b);
                assert_eq!((b.instance, b.deployment), (Nat::from(id), Nat::from(1)));
                rows.extend(b.protocol);
                rows.push(b.annotation);
            }
            rows.sort();
            rows.dedup();
            check(&rows, "R33", &[0, 1, 0], expected);
        }
    }
}
