package ai.forgeaip.aipserver;

import net.fabricmc.api.ModInitializer;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerLifecycleEvents;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * The start-up tick rate of a server wrapped by the Rust launcher (`aipserver run --tps N`, docs/proposed/FABRIC-ENGINE-v1.md):
 * -Daipserver.tps=N is vanilla's `/tick rate N`, applied once when the server has started. Nothing else changes; /tick and Carpet
 * keep working afterwards.
 */
public final class AipServer implements ModInitializer {
    private static final Logger LOG = LoggerFactory.getLogger("aipserver");

    @Override
    public void onInitialize() {
        ServerLifecycleEvents.SERVER_STARTED.register(server -> {
            String dump = System.getProperty("aipserver.dump");
            if (dump != null && !dump.isEmpty()) {
                try {
                    Dump.write(java.nio.file.Path.of(dump));
                    LOG.info("block-state facts written to {}", dump);
                } catch (java.io.IOException e) {
                    throw new java.io.UncheckedIOException(e);
                }
            }
            String tps = System.getProperty("aipserver.tps");
            if (tps == null || tps.isEmpty()) return;
            float r = Float.parseFloat(tps);
            if (!(r >= 20.0f && r <= 10000.0f)) throw new IllegalArgumentException("aipserver.tps: 20..10000, not " + tps);
            server.tickRateManager().setTickRate(r);
            LOG.info("tick rate {} (aipserver.tps)", r);
        });
    }
}
