# The programs are built already, see packaging/docker.sh
FROM alpine:3
ARG TARGETARCH
COPY $TARGETARCH/ /
WORKDIR /work
ENTRYPOINT ["pingpong"]
