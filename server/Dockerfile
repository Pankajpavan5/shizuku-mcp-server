FROM rust:1.84-slim AS build
WORKDIR /app
COPY Cargo.toml ./
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim
RUN useradd --create-home --uid 10001 app
COPY --from=build /app/target/release/shizuku-gateway /usr/local/bin/shizuku-gateway
USER app
ENV PORT=10000
EXPOSE 10000
CMD ["shizuku-gateway"]
