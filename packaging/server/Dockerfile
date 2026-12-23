# Built by .github/workflows/server.yml from the finished programs:
#   dist/amd64/link-relay-server and dist/arm64/link-relay-server
# No RUN lines, so either system can be built on any computer.
FROM debian:stable-slim
ARG TARGETARCH
COPY dist/${TARGETARCH}/link-relay-server /usr/local/bin/
COPY packaging/server/entrypoint.sh /usr/local/bin/entrypoint.sh
ENV LINK_RELAY_DATA=/data LINK_RELAY_WATCH_FOLDER=/watch
VOLUME /data
EXPOSE 47126
HEALTHCHECK --start-period=10s CMD link-relay-server status >/dev/null
ENTRYPOINT ["entrypoint.sh"]
CMD ["run"]
