use ank_proto::v1::kernel_service_client::KernelServiceClient;
use anyhow::{Context, Result};
use std::time::Duration;
use tonic::codegen::InterceptedService;
use tonic::metadata::MetadataValue;
use tonic::transport::Channel;
use tonic::Request;

#[derive(Clone)]
pub(crate) struct CitadelInterceptor {
    pub(crate) tenant_id: Option<String>,
    pub(crate) session_key: Option<String>,
}

impl tonic::service::Interceptor for CitadelInterceptor {
    fn call(&mut self, mut request: Request<()>) -> Result<Request<()>, tonic::Status> {
        if let Some(tenant) = &self.tenant_id {
            let val = MetadataValue::try_from(tenant).map_err(|_| {
                tonic::Status::invalid_argument("Invalid ASCII characters in AEGIS_TENANT_ID")
            })?;
            request.metadata_mut().insert("x-citadel-tenant", val);
        }
        if let Some(key) = &self.session_key {
            let val = MetadataValue::try_from(key).map_err(|_| {
                tonic::Status::invalid_argument("Invalid ASCII characters in AEGIS_SESSION_KEY")
            })?;
            request.metadata_mut().insert("x-citadel-key", val);
        }
        Ok(request)
    }
}

pub(crate) type AegisClient = KernelServiceClient<InterceptedService<Channel, CitadelInterceptor>>;

pub(crate) async fn create_client(
    server_url: &str,
    tenant: Option<String>,
    key: Option<String>,
) -> Result<AegisClient> {
    let channel = Channel::from_shared(server_url.to_string())?
        .connect_timeout(Duration::from_secs(5))
        .tcp_keepalive(Some(Duration::from_secs(30)))
        .connect()
        .await
        .context("Failed to connect to the ANK Server")?;

    let interceptor = CitadelInterceptor {
        tenant_id: tenant,
        session_key: key,
    };

    Ok(KernelServiceClient::with_interceptor(channel, interceptor))
}

pub(crate) fn handle_grpc_err(err: tonic::Status) {
    if err.code() == tonic::Code::Unauthenticated {
        eprintln!("Access denied: Please check your Citadel credentials (AEGIS_TENANT_ID / AEGIS_SESSION_KEY)");
    } else {
        eprintln!("gRPC Error ({}): {}", err.code(), err.message());
    }
}
