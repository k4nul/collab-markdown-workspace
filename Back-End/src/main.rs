use std::{env, io, net::SocketAddr};

use collab_markdown_backend::{AppState, serve};

fn parse_port(value: &str) -> io::Result<u16> {
    value.parse().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "PORT must be a valid unsigned 16-bit integer",
        )
    })
}

fn parse_address(host: &str, port: u16) -> io::Result<SocketAddr> {
    format!("{host}:{port}").parse().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "HOST and PORT must form a socket address",
        )
    })
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let host = env::var("HOST").unwrap_or_else(|_| "127.0.0.1".to_owned());
    let port = match env::var("PORT") {
        Ok(value) => parse_port(&value)?,
        Err(env::VarError::NotPresent) => 4000,
        Err(error) => return Err(io::Error::new(io::ErrorKind::InvalidInput, error)),
    };
    let admin_token = env::var("API_TOKEN").map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "API_TOKEN must be set before starting the backend",
        )
    })?;
    let data_directory = env::var("COLLAB_DATA_DIR").unwrap_or_else(|_| "./data".to_owned());
    let address = parse_address(&host, port)?;
    serve(AppState::open(admin_token, data_directory)?, address).await
}

#[cfg(test)]
mod tests {
    use super::{parse_address, parse_port};

    #[test]
    fn configured_port_rejects_invalid_values() {
        assert_eq!(parse_port("4000").unwrap(), 4000);
        assert!(parse_port("not-a-port").is_err());
        assert!(parse_port("70000").is_err());
    }

    #[test]
    fn configured_address_rejects_invalid_host_values() {
        assert_eq!(
            parse_address("127.0.0.1", 4000).unwrap().to_string(),
            "127.0.0.1:4000"
        );
        assert!(parse_address("not a host", 4000).is_err());
    }
}
