// Spec: docs/specs/rune-backend.md. Resolve the Android companion of the
// already locked Rust dependency. A separate checkout can silently mismatch
// JNI method descriptors, especially when a build machine reuses its cache.
import groovy.json.JsonSlurper

val workspaceRoot = rootProject.projectDir.resolve("../../..").canonicalFile
val cargoGraph = providers.exec {
    workingDir(workspaceRoot)
    commandLine("cargo", "metadata", "--format-version", "1", "--locked", "--offline")
}.standardOutput.asText.get()
val metadata = JsonSlurper().parseText(cargoGraph) as Map<*, *>
val packages = metadata["packages"] as List<*>
val runePackage = packages.filterIsInstance<Map<*, *>>().single { it["name"] == "rune" }
val source = runePackage["source"] as String
require(source.startsWith("git+https://github.com/anomalyco/rune?rev=") &&
        source.substringAfter("?rev=").substringBefore("#") == source.substringAfter("#") &&
        source.substringAfter("#").matches(Regex("[0-9a-f]{40}"))) {
    "Rune must be pinned by full git revision in the Rust workspace"
}
val kotlinSources = file(runePackage["manifest_path"] as String).parentFile.resolve("android/src/main/java")
require(kotlinSources.resolve("dev/rune/RuneActivity.kt").isFile &&
        kotlinSources.resolve("dev/rune/RuneView.kt").isFile) {
    "Missing Android host in the pinned Rune dependency. Run cargo fetch --locked."
}
project.extra["runeJavaSource"] = kotlinSources
