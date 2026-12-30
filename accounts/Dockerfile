# SPDX-License-Identifier: GPL-3.0-or-later
ARG NODE_IMAGE=node:22-bookworm-slim
FROM ${NODE_IMAGE} AS base
WORKDIR /app
RUN mkdir /ipc /home/node/service && chown node:node /ipc /home/node/service
USER node

FROM base AS render
COPY accounts/render-worker.mjs ./accounts/
CMD ["node","accounts/render-worker.mjs"]

FROM base AS dependencies
WORKDIR /home/node/service
COPY --chown=node:node accounts/package.json accounts/package-lock.json ./
RUN npm ci --omit=dev --ignore-scripts --no-audit --no-fund

FROM base AS studio
COPY --from=dependencies /home/node/service/node_modules ./accounts/node_modules
COPY accounts/*.mjs accounts/mcp-connect.css ./accounts/
COPY site/mobile/ ./site/mobile/
COPY site/manrope.woff2 site/Manrope-LICENSE.txt ./site/
CMD ["node","accounts/server.mjs"]
