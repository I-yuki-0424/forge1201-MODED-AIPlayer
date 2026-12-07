# docker/bot.Dockerfile
# Bot system (Node.js) container
# ─────────────────────────────────────────────────────────────
# Used by the bot-system service of docker/forge-server/compose.yaml.
#       Standalone build: docker build -f docker/bot.Dockerfile . -t forgeaip-bot
# ─────────────────────────────────────────────────────────────

FROM node:22-slim

WORKDIR /app

# copy the dependency files first so the npm layer is cached
COPY package*.json ./
RUN npm ci --omit=dev

# copy the sources
COPY src/       ./src/
COPY tests/     ./tests/
COPY public/    ./public/
COPY data/      ./data/
COPY index.js   ./

# log and debug output directories
RUN mkdir -p /app/data /app/results

# WebUI / debug WS ports
EXPOSE 3000 3001

CMD ["node", "index.js"]
