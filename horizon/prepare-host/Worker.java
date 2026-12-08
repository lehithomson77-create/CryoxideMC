/*
 * CryoxideMC: an exporter worker inside the app on iPhone. The same steps as Horizon's
 * PrepareWorker (mods/horizon/src/test/java/dev/horizonlab/parity/PrepareWorker.java), which
 * reads its tasks from standard input in a JVM of its own; here Host calls start() once and
 * task() for each exporter, in this worker's own class loader.
 *
 * Derived from Horizon's PrepareWorker. Copyright (C) 2026 Frost Studios and Horizon's authors.
 * GNU LGPL v3 or later, as Horizon.
 */
package dev.cryoxide.prepare;

import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import net.minecraft.core.*;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.tags.*;

public final class Worker {
    private static final List<Runnable> RESETS = new ArrayList<>();

    private Worker() {}

    private static <T> Runnable restoreTags(Registry<T> registry) {
        var tags = new HashMap<TagKey<T>, List<Holder<T>>>();
        registry.getTags().forEach(tag -> tags.put(tag.key(), tag.stream().toList()));
        return () -> registry.prepareTagReload(new TagLoader.LoadResult<>(registry.key(), tags)).apply();
    }

    /** Vanilla's bootstrap, once for this worker. */
    public static void start() {
        PrintStream out = System.out;
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        // Bootstrap replaces System.out with its logger: Host keeps the streams.
        System.setOut(out);
        for (var registry : BuiltInRegistries.REGISTRY) RESETS.add(restoreTags(registry));
        System.setProperty("horizon.prepare.reuse", "true");
    }

    /** One exporter's main, its output appended to `log`: "" when it worked, else the error. */
    public static String task(String log, String main, String[] args) {
        PrintStream previousOut = System.out, previousErr = System.err;
        String error = "";
        try (var file = new PrintStream(Files.newOutputStream(Path.of(log),
                StandardOpenOption.CREATE, StandardOpenOption.APPEND), true, StandardCharsets.UTF_8)) {
            System.setOut(file);
            System.setErr(file);
            try {
                Class.forName("dev.horizonlab.parity." + main, true, Worker.class.getClassLoader())
                    .getMethod("main", String[].class).invoke(null, (Object) args);
            } catch (Throwable failure) {
                Throwable cause = failure;
                while (cause instanceof java.lang.reflect.InvocationTargetException && cause.getCause() != null) {
                    cause = cause.getCause();
                }
                cause.printStackTrace(file);
                error = cause.toString();
            } finally {
                for (var reset : RESETS) reset.run();
            }
        } catch (IOException e) {
            error = e.toString();
        } finally {
            System.setOut(previousOut);
            System.setErr(previousErr);
        }
        return error;
    }
}
