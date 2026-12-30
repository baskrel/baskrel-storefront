FROM docker.io/library/rust:1-bookworm AS build
WORKDIR /build
COPY . .
RUN cargo build --locked --release --bin baskrel-storefront

FROM docker.io/library/postgres:17-bookworm
WORKDIR /shop
COPY --from=build /build/target/release/baskrel-storefront /usr/local/bin/
COPY LICENSE .
COPY fixtures/ fixtures/
ENV BASKREL_CONTAINER=1
USER postgres
ENTRYPOINT ["baskrel-storefront"]
CMD ["import-demo"]
