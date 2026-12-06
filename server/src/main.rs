use shizuku_gateway::{app, read_config, AppState, PROTOCOL};

#[tokio::main]
async fn main() {
    let cfg = read_config();
    let port = cfg.port;
    let state = AppState::new(cfg);
    let router = app(state.clone());
    let listener = match tokio::net::TcpListener::bind(("0.0.0.0", port)).await {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("bind error: {err}");
            std::process::exit(1);
        }
    };
    println!(
        "shizuku-gateway {} listening on :{} (protocol v{})",
        env!("CARGO_PKG_VERSION"),
        port,
        PROTOCOL
    );
    let server = axum::serve(listener, router).with_graceful_shutdown(shutdown_signal());
    if let Err(err) = server.await {
        eprintln!("server error: {err}");
        state.audit("server", "", "", "INTERNAL", &err.to_string());
        std::process::exit(1);
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
