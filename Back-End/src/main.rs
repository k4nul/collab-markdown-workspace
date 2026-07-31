use std::{env, io, net::SocketAddr};

use collab_markdown_backend::{AppState, serve};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let host = env::var("HOST").unwrap_or_else(|_| "127.0.0.1".to_owned());
    let port = env::var("PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(4000);
    let admin_token = env::var("API_TOKEN").map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "API_TOKEN must be set before starting the backend",
        )
    })?;
    let data_directory = env::var("COLLAB_DATA_DIR").unwrap_or_else(|_| "./data".to_owned());
    let address: SocketAddr = format!("{host}:{port}")
        .parse()
        .expect("HOST and PORT must form a socket address");
    serve(AppState::open(admin_token, data_directory)?, address).await
}
