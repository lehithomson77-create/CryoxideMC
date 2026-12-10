/*
 * CryoxideMC: runs Horizon's preparation Java inside the app on iPhone, where no other program
 * can be started. Horizon's preparer (horizon-prepare) starts `java` processes on a computer;
 * on iPhone its Java calls come here instead (jvm_ios.rs), one at a time, in the one Java VM the
 * app has (OpenJDK Mobile, Zero interpreter, no JIT).
 *
 * Each process becomes a class loader of its own: a one-off run (`java -cp ... Main args`) gets
 * a fresh one, and an exporter worker keeps one for its lifetime, as its JVM would.
 *
 * Copyright (C) 2026 Frost Studios. GNU AGPL v3 or later.
 */
package dev.cryoxide.prepare;

import java.io.*;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.jar.JarFile;

public final class Host {
    /** Deep recursion in vanilla's codecs: an interpreter needs a larger stack,
     *  but kept compact on iOS so Jetsam doesn't kill the process. */
    private static final long STACK = 32L << 20;

    private static final class Worker {
        final URLClassLoader loader;
        final Method task;

        Worker(URLClassLoader loader, Method task) {
            this.loader = loader;
            this.task = task;
        }
    }

    private static final Map<String, Worker> WORKERS = new HashMap<>();

    private Host() {}

    /**
     * One request from the app, its fields joined by U+001F: what to do and its arguments.
     * Returns "" when it worked, else what went wrong.
     */
    public static String call(String request) {
        String[] f = request.split("\u001f", -1);
        try {
            switch (f[0]) {
                case "java": return java(f[1], Arrays.copyOfRange(f, 2, f.length));
                case "worker": return worker(f[1], f[2]);
                case "task": return task(f[1], f[2], f[3], Arrays.copyOfRange(f, 4, f.length));
                case "close": return close(f[1]);
                case "ping": return "";
                default: return "unknown request " + f[0];
            }
        } catch (Throwable t) {
            return describe(t);
        }
    }

    private static String describe(Throwable t) {
        while (t instanceof InvocationTargetException && t.getCause() != null) t = t.getCause();
        StringWriter text = new StringWriter();
        t.printStackTrace(new PrintWriter(text));
        String s = text.toString();
        return s.isEmpty() ? t.toString() : s;
    }

    private static URL[] urls(List<String> entries) throws IOException {
        List<URL> urls = new ArrayList<>();
        for (String entry : entries) {
            if (entry.isEmpty()) continue;
            urls.add(Path.of(entry).toAbsolutePath().toUri().toURL());
        }
        return urls.toArray(new URL[0]);
    }

    private static List<String> split(String classpath) {
        return Arrays.asList(classpath.split(File.pathSeparator));
    }

    /** Runs `body` on a thread with a large stack and `loader` as its context loader. */
    private static void onBigStack(ClassLoader loader, String name, ThrowingRunnable body) throws Throwable {
        Throwable[] failure = new Throwable[1];
        Thread thread = new Thread(null, () -> {
            try {
                body.run();
            } catch (Throwable t) {
                failure[0] = t;
            }
        }, name, STACK);
        thread.setContextClassLoader(loader);
        thread.start();
        thread.join();
        if (failure[0] != null) throw failure[0];
    }

    private interface ThrowingRunnable {
        void run() throws Throwable;
    }

    /**
     * `java [options] (-cp CP Main | -jar JAR) args`, with output to the file `log` (the
     * preparer's log for this step). JVM options (-Xmx, -XX:...) are this VM's already.
     */
    private static String java(String log, String[] argv) throws Throwable {
        List<String> classpath = new ArrayList<>();
        String main = null;
        int i = 0;
        for (; i < argv.length; i++) {
            String a = argv[i];
            if (a.equals("-cp") || a.equals("-classpath") || a.equals("--class-path")) {
                classpath.addAll(split(argv[++i]));
            } else if (a.equals("-jar")) {
                String jar = argv[++i];
                classpath.add(jar);
                try (JarFile file = new JarFile(jar)) {
                    var attributes = file.getManifest().getMainAttributes();
                    main = attributes.getValue("Main-Class");
                    String more = attributes.getValue("Class-Path");
                    if (more != null) {
                        Path dir = Path.of(jar).toAbsolutePath().getParent();
                        for (String entry : more.trim().split("\\s+")) classpath.add(dir.resolve(entry).toString());
                    }
                }
                i++;
                break;
            } else if (a.startsWith("-D")) {
                int eq = a.indexOf('=');
                if (eq > 2) System.setProperty(a.substring(2, eq), a.substring(eq + 1));
                else System.setProperty(a.substring(2), "");
            } else if (a.startsWith("-")) {
                // -Xmx, -Xverify, -XX: this VM's own settings stand.
            } else {
                main = a;
                i++;
                break;
            }
        }
        if (main == null) return "no main class in " + String.join(" ", argv);
        String[] args = Arrays.copyOfRange(argv, i, argv.length);
        URLClassLoader loader = new URLClassLoader("cryoxide-run", urls(classpath), ClassLoader.getPlatformClassLoader());
        String mainClass = main;
        PrintStream out = System.out, err = System.err;
        try (PrintStream file = new PrintStream(new FileOutputStream(log, true), true, StandardCharsets.UTF_8)) {
            System.setOut(file);
            System.setErr(file);
            try {
                onBigStack(loader, "cryoxide-" + mainClass, () ->
                    Class.forName(mainClass, true, loader).getMethod("main", String[].class).invoke(null, (Object) args));
            } catch (Throwable t) {
                String text = describe(t);
                file.println(text);
                return text;
            }
        } finally {
            System.setOut(out);
            System.setErr(err);
            try { loader.close(); } catch (IOException ignored) {}
            System.gc();
        }
        return "";
    }

    /** Starts exporter worker `name` on `classpath` (Worker's own folder first). */
    private static String worker(String name, String classpath) throws Throwable {
        close(name);
        URLClassLoader loader = new URLClassLoader("cryoxide-" + name, urls(split(classpath)), ClassLoader.getPlatformClassLoader());
        Class<?> type = Class.forName("dev.cryoxide.prepare.Worker", true, loader);
        Method start = type.getMethod("start");
        Method task = type.getMethod("task", String.class, String.class, String[].class);
        onBigStack(loader, "cryoxide-" + name + "-start", () -> start.invoke(null));
        WORKERS.put(name, new Worker(loader, task));
        return "";
    }

    /** One exporter on worker `name`: "" or its failure, as PrepareWorker replies. */
    private static String task(String name, String log, String main, String[] args) throws Throwable {
        Worker worker = WORKERS.get(name);
        if (worker == null) return "no worker " + name;
        String[] reply = new String[1];
        onBigStack(worker.loader, "cryoxide-" + name + "-" + main, () ->
            reply[0] = (String) worker.task.invoke(null, log, main, args));
        return reply[0] == null ? "" : reply[0];
    }

    private static String close(String name) {
        Worker removed = WORKERS.remove(name);
        if (removed != null) {
            try { removed.loader.close(); } catch (IOException ignored) {}
            System.gc();
        }
        return "";
    }
}
