default:
	@echo "Building (Release)...";
	cargo build --release --color=always -p schemsearch-cli

sql:
	@echo "Building (Release)...";
	cargo build --release --color=always -p schemsearch-cli --features sql

debug:
	@echo "Building (Debug)...";
	cargo build -p schemsearch-cli

install: default
	@echo "Installing...";
	install -Dm755 target/release/schemsearch-cli /usr/bin/schemsearch

uninstall:
	@echo "Uninstalling...";
	rm -f /usr/bin/schemsearch

JAVA_SRC := schemsearch-java/java/src
JAVA_OUT := target/java

.PHONY: java java-test

java:
	@echo "Building Java...";
	cargo build --release --color=always -p schemsearch-java
	rm -rf $(JAVA_OUT)/classes $(JAVA_OUT)/test-classes
	javac --release 17 -Xlint:all -Werror -d $(JAVA_OUT)/classes $$(find $(JAVA_SRC)/main/java -name '*.java')
	jar --create --file $(JAVA_OUT)/schemsearch.jar -C $(JAVA_OUT)/classes .

java-test: java
	@echo "Testing Java...";
	javac --release 17 -Xlint:all -Werror -cp $(JAVA_OUT)/schemsearch.jar -d $(JAVA_OUT)/test-classes $$(find $(JAVA_SRC)/test/java -name '*.java')
	java -Xcheck:jni --enable-native-access=ALL-UNNAMED -Djava.library.path=target/release -cp $(JAVA_OUT)/schemsearch.jar:$(JAVA_OUT)/test-classes de.chaoscaot.schemsearch.SchemSearchTest tests

clean:
	@echo "Cleaning...";
	cargo clean