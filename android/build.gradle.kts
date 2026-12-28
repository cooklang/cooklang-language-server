// The Kotlin bindings as an Android library. scripts/build-kotlin.sh fills
// src/main; the release workflow publishes it with -Pversion=<version>.
plugins {
    id("com.android.library") version "8.2.0"
    id("org.jetbrains.kotlin.android") version "1.9.22"
    id("maven-publish")
}

group = "org.cooklang"

android {
    namespace = "org.cooklang.editor"
    compileSdk = 34

    defaultConfig {
        minSdk = 26
        consumerProguardFiles("consumer-rules.pro")
        aarMetadata {
            minCompileSdk = 21
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    kotlinOptions {
        jvmTarget = "1.8"
    }
    publishing {
        singleVariant("release") {
            withSourcesJar()
        }
    }
}

dependencies {
    implementation("net.java.dev.jna:jna:5.14.0@aar")
    implementation("androidx.annotation:annotation:1.7.0")
}

publishing {
    publications {
        register<MavenPublication>("release") {
            artifactId = "cooklang-editor-support"
            afterEvaluate {
                from(components["release"])
            }
            pom {
                name.set("CooklangEditorSupport")
                description.set("Highlighting and suggestions for Cooklang text")
                url.set("https://github.com/cooklang/cooklang-language-server")
                licenses {
                    license {
                        name.set("MIT License")
                        url.set("https://opensource.org/licenses/MIT")
                    }
                }
                scm {
                    url.set("https://github.com/cooklang/cooklang-language-server")
                }
            }
        }
    }
    repositories {
        maven {
            name = "GitHubPackages"
            url = uri("https://maven.pkg.github.com/cooklang/cooklang-language-server")
            credentials {
                username = System.getenv("GITHUB_ACTOR")
                password = System.getenv("GITHUB_TOKEN")
            }
        }
    }
}
