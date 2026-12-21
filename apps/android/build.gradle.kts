import java.io.ByteArrayOutputStream
import javax.inject.Inject
import org.gradle.api.provider.ValueSource
import org.gradle.api.provider.ValueSourceParameters

plugins {
    id("com.android.application") version "9.5.3"
}

val workspaceDir: File = rootDir.resolve("../..").canonicalFile

val workspaceVersion: String = run {
    val manifest = workspaceDir.resolve("Cargo.toml").readText()
    val section = manifest.substringAfter("[workspace.package]")
    Regex("""(?m)^version = "([^"]+)"""").find(section)?.groupValues?.get(1)
        ?: throw GradleException("no version in [workspace.package] of Cargo.toml")
}

abstract class MinutesSince2026 : ValueSource<Int, ValueSourceParameters.None> {
    override fun obtain(): Int =
        27_000_000 + ((System.currentTimeMillis() / 1000 - 1_767_225_600) / 60).toInt()
}

val appVersionCode: Int = providers.gradleProperty("patchwork.versionCode").map(String::toInt)
    .orElse(providers.of(MinutesSince2026::class) {})
    .get()

val minApiLevel = 30

android {
    namespace = "dev.patchwork.ade.android"
    compileSdk = 37

    defaultConfig {
        applicationId = "dev.patchwork.ade.android"
        minSdk = minApiLevel
        targetSdk = 36
        versionName = workspaceVersion
        versionCode = appVersionCode
        manifestPlaceholders["appLabel"] = "Patchwork"
    }

    sourceSets {
        getByName("main") {
            manifest.srcFile("AndroidManifest.xml")
            kotlin.directories.add("host")
            res.directories.add("res")
        }
    }

    signingConfigs {
        create("release") {
            val keystore = providers.environmentVariable("PATCHWORK_ANDROID_KEYSTORE").orNull
            if (keystore != null) {
                storeFile = file(keystore)
                storePassword = providers.environmentVariable("PATCHWORK_ANDROID_KEYSTORE_PASSWORD").orNull
                keyAlias = providers.environmentVariable("PATCHWORK_ANDROID_KEY_ALIAS").orNull
                keyPassword = storePassword
            } else {
                initWith(getByName("debug"))
            }
        }
    }

    buildTypes {
        getByName("debug") {
            applicationIdSuffix = ".dev"
            manifestPlaceholders["appLabel"] = "Patchwork Dev"
        }
        getByName("release") {
            signingConfig = signingConfigs.getByName("release")
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    packaging {
        jniLibs {
            useLegacyPackaging = false
            keepDebugSymbols += "**/*.so"
        }
    }
}

abstract class CargoBuild @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:Input abstract val abis: ListProperty<String>
    @get:Input abstract val release: Property<Boolean>
    @get:Input abstract val workspace: Property<String>
    @get:Input abstract val ndk: Property<String>
    @get:Input abstract val minApi: Property<Int>
    @get:Input abstract val versionCode: Property<Int>
    @get:OutputDirectory abstract val jniLibs: DirectoryProperty

    @TaskAction
    fun build() {
        val root = File(workspace.get())
        val toolchain = File(ndk.get(), "toolchains/llvm/prebuilt/linux-x86_64/bin")
        val dev = !release.get()
        val catalog = if (dev) {
            val out = ByteArrayOutputStream()
            exec.exec {
                workingDir = root
                commandLine("cargo", "run", "-q", "-p", "patchwork-services", "--example", "model_catalog")
                standardOutput = out
            }
            out.toString().trim()
        } else {
            ""
        }
        val profile = if (dev) "debug" else "release"
        val targets = abis.get().map { abi ->
            val triple = when (abi) {
                "x86_64" -> "x86_64-linux-android"
                "arm64-v8a" -> "aarch64-linux-android"
                else -> throw GradleException("unsupported ABI: $abi")
            }
            abi to triple
        }
        jniLibs.get().asFile.deleteRecursively()
        if (targets.isEmpty()) return
        exec.exec {
            workingDir = root
            environment("ANDROID_NDK_HOME", ndk.get())
            environment("PATCHWORK_ANDROID_VERSION_CODE", versionCode.get().toString())
            for ((_, triple) in targets) {
                val envTriple = triple.replace('-', '_')
                val clang = File(toolchain, "$triple${minApi.get()}-clang").path
                environment("CC_$envTriple", clang)
                environment("CXX_$envTriple", "$clang++")
                environment("AR_$envTriple", File(toolchain, "llvm-ar").path)
                environment("CARGO_TARGET_${envTriple.uppercase()}_LINKER", clang)
            }
            if (dev) {
                environment("PATCHWORK_ANDROID_DEV", "1")
                environment("PATCHWORK_ANDROID_MODELS", catalog)
                environment("CARGO_PROFILE_DEV_OPT_LEVEL", "2")
            } else {
                environment.remove("PATCHWORK_ANDROID_DEV")
                environment.remove("PATCHWORK_ANDROID_MODELS")
            }
            val args = mutableListOf("cargo", "build", "-p", "patchwork-android")
            for ((_, triple) in targets) {
                args += listOf("--target", triple)
            }
            if (!dev) args += "--release"
            commandLine(args)
        }
        for ((abi, triple) in targets) {
            val lib = root.resolve("target/$triple/$profile/libpatchwork_android.so")
            lib.copyTo(jniLibs.get().asFile.resolve("$abi/libpatchwork_android.so"), overwrite = true)
        }
    }
}

val abiList: List<String> = providers.gradleProperty("abis").orNull
    ?.split(",")?.map(String::trim)?.filter(String::isNotEmpty)
    ?: listOf("x86_64", "arm64-v8a")

val ndkDir: Provider<String> = providers.environmentVariable("ANDROID_NDK_HOME").orElse(
    androidComponents.sdkComponents.sdkDirectory.map { sdk ->
        val versions = sdk.asFile.resolve("ndk").listFiles()?.filter(File::isDirectory).orEmpty()
        versions.maxByOrNull { dir -> dir.name.split('.').map { it.toIntOrNull() ?: 0 }.fold(0L) { acc, n -> acc * 100_000 + n } }
            ?.path ?: throw GradleException("no NDK under ${sdk.asFile}/ndk; set ANDROID_NDK_HOME")
    },
)

androidComponents {
    onVariants { variant ->
        val name = variant.name.replaceFirstChar(Char::uppercase)
        val cargo = tasks.register<CargoBuild>("cargoBuild$name") {
            abis.set(abiList)
            release.set(variant.buildType == "release")
            workspace.set(workspaceDir.path)
            ndk.set(ndkDir)
            minApi.set(minApiLevel)
            versionCode.set(appVersionCode)
            jniLibs.set(layout.buildDirectory.dir("cargo/${variant.name}"))
            outputs.upToDateWhen { false }
        }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(cargo, CargoBuild::jniLibs)
    }
}
