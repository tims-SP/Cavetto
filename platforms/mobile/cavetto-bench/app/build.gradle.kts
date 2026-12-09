plugins {
    id("com.android.application")
}

android {
    namespace = "app.cavetto.bench"
    compileSdk = 35

    defaultConfig {
        applicationId = "app.cavetto.bench"
        minSdk = 31
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"

        ndk {
            abiFilters += listOf("arm64-v8a", "x86_64")
        }
    }

    flavorDimensions += "framework"
    productFlavors {
        create("solid") {
            dimension = "framework"
            applicationIdSuffix = ".solid"
            manifestPlaceholders["appLabel"] = "Cavetto Bench Solid"
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}
