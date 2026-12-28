//! The SDK owns JSON-RPC framing, capability negotiation and request IDs.
//! Only curated query tools enter this transport. No child commands or files.
mod session;
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResult, Content, Implementation, ListToolsResult,
        PaginatedRequestParams, ServerCapabilities, ServerInfo, Tool,
    },
    service::RequestContext,
    transport::stdio,
};
use serde_json::Value;
use triai_cli::client::TOOLS;

struct Proxy {
    definitions: Vec<Tool>,
    session: session::Session,
}

impl Proxy {
    fn new(session: session::Session) -> Result<Self, ()> {
        macro_rules! catalog {
            ($($name:literal),+) => {
                [$(include_str!(concat!("../../../../integrations/v1/tools/",$name,".json"))),+]
            }
        }
        let definitions = catalog!(
            "context",
            "search",
            "references",
            "calls",
            "trace",
            "impact",
            "query",
            "explain"
        )
        .into_iter()
        .zip(TOOLS)
        .map(|(raw, op)| {
            let tool: Tool = serde_json::from_str(raw).map_err(|_| ())?;
            if tool.name.strip_prefix("triai_") != Some(op) || tool.output_schema.is_none() {
                return Err(());
            }
            Ok(tool)
        })
        .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { definitions, session })
    }
}

impl ServerHandler for Proxy {
    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("triai", env!("CARGO_PKG_VERSION")))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.definitions.iter().find(|t| t.name == name).cloned()
    }

    async fn list_tools(
        &self,
        params: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        if params.is_some_and(|p| p.cursor.is_some()) {
            return Err(ErrorData::invalid_params("BAD_CURSOR", None));
        }
        Ok(ListToolsResult::with_all_items(self.definitions.clone()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = request
            .name
            .strip_prefix("triai_")
            .and_then(|s| TOOLS.iter().copied().find(|&op| op == s))
            .ok_or_else(|| ErrorData::invalid_params("UNKNOWN_TOOL", None))?;
        let args = Value::Object(request.arguments.unwrap_or_default());
        let failure = |code: &str| CallToolResult::error(vec![Content::text(code.to_owned())]);
        Ok(match self.session.call(op,args,context).await {
            Ok(output)=>CallToolResult::structured(output),
            Err(err)=>failure(&err.code()),
        })
    }
}

pub fn run() -> Result<(), ()> {
    serve(session::Session::default())
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub(super) fn run_desktop(workspace: String) -> Result<(), ()> {
    serve(session::Session::desktop(workspace))
}

fn serve(session: session::Session) -> Result<(), ()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|_| ())?;
    let outcome = runtime.block_on(async {
        let service = Proxy::new(session)?.serve(stdio()).await.map_err(|_| ())?;
        match service.waiting().await.map_err(|_| ())? {
            rmcp::service::QuitReason::JoinError(_) => Err(()),
            _ => Ok(()),
        }
    });
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    outcome
}
