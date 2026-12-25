import java.util.Properties

plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

val qaBuild = providers.gradleProperty("saydeskQa")
    .orElse(providers.environmentVariable("SAYDESK_QA")).orNull == "true"
val releaseKeys = Properties()
val keyFile = rootProject.file("key.properties")
if (!qaBuild && keyFile.isFile) keyFile.inputStream().use { releaseKeys.load(it) }

android {
    namespace = "com.neyamat.remote_pc_agent"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        manifestPlaceholders["appLabel"] = "SayDesk"
        // TODO: Specify your own unique Application ID (https://developer.android.com/studio/build/application-id.html).
        applicationId = "com.neyamat.remote_pc_agent"
        // You can update the following values to match your application needs.
        // For more information, see: https://flutter.dev/to/review-gradle-config.
        minSdk = flutter.minSdkVersion
        targetSdk = flutter.targetSdkVersion
        // Uses the version code from pubspec.yaml. When using split APKs, 1000 * ABI_VERSION
        // is added automatically by Flutter. (https://developer.android.com/studio/build/configure-apk-splits#configure-APK-versions)
        // You can force using the value of versionCode by specifying the `-P force-version-code-ignoring-abi=true`
        // flag during build.
        versionCode = flutter.versionCode
        versionName = flutter.versionName
    }

    signingConfigs {
        if (releaseKeys.isNotEmpty()) {
            create("production") {
                storeFile = rootProject.file(releaseKeys.getProperty("storeFile"))
                storePassword = releaseKeys.getProperty("storePassword")
                keyAlias = releaseKeys.getProperty("keyAlias")
                keyPassword = releaseKeys.getProperty("keyPassword")
            }
        }
    }
    buildTypes {
        release {
            if (qaBuild) {
                applicationIdSuffix = ".qa"
                manifestPlaceholders["appLabel"] = "SayDesk QA"
                versionNameSuffix = "-qa"
                signingConfig = signingConfigs.getByName("debug")
            } else {
                // With no android/key.properties the test key signs it, so
                // anybody can build. Such an APK installs over another one
                // only when both were signed on the same PC.
                signingConfig = signingConfigs.findByName("production")
                    ?: signingConfigs.getByName("debug")
            }
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}
