# Built by .github/workflows/server.yml from the finished programs:
#   dist/amd64/torrent-link-relay-server and dist/arm64/torrent-link-relay-server
# No RUN lines, so either system can be built on any computer.
FROM debian:stable-slim
ARG TARGETARCH
COPY dist/${TARGETARCH}/torrent-link-relay-server /usr/local/bin/
COPY packaging/server/entrypoint.sh /usr/local/bin/entrypoint.sh
ENV TORRENT_LINK_RELAY_DATA=/data TORRENT_LINK_RELAY_WATCH_FOLDER=/watch
VOLUME /data
EXPOSE 47126
HEALTHCHECK --start-period=10s CMD torrent-link-relay-server status >/dev/null
ENTRYPOINT ["entrypoint.sh"]
CMD ["run"]
