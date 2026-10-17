use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(tags(
    (name = "Afterplay", description = "REST endpoints of the afterplay service")
))]
pub struct ApiDoc;
