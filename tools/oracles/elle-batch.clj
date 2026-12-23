;; Batch driver for elle-cli: checks many histories in one JVM.
;;
;; Run with the elle-cli standalone jar on the class path:
;;   java -Xmx1g -XX:+ExitOnOutOfMemoryError -cp elle-cli.jar clojure.main elle-batch.clj
;;
;; Protocol (one JSON object per line):
;;   stdout, first line:  {"ready":true}
;;   stdin, per request:  {"id":N,"deadline_ms":MS,"args":["--model","list-append",...,"FILE"],
;;                         "models":["serializable",...]}   ("models" optional)
;;   stdout, per request: {"id":N,"valid":"true|false|unknown","anomaly_types":[...],
;;                         "not":[...],"also_not":[...],"ms":F,
;;                         "models":{"serializable":{"valid":"...","anomaly_types":[...]},...}}
;;                     or {"id":N,"error":"..."}
;; The arguments are parsed with elle-cli's own option table and the file is
;; read and checked with elle-cli's own functions, exactly as `elle-cli ARGS`
;; would check it, so a verdict equals that of a separate elle-cli run.
;; With "models", the verdict for each listed model is derived from the
;; anomalies this one run found, with Elle's own rule (elle.txn/result-map):
;; false if a found anomaly is in prohibited-anomaly-types for that model,
;; unknown if one is in reportable-anomaly-types, true otherwise. That
;; equals a separate run for the model when this run's consistency models
;; prohibit everything the listed model does and need the same dependency
;; graph (elle.txn/additional-graphs); see ADR 0025.
;; Anything else written to standard output (for example logging) goes to
;; standard error. A request still running DEADLINE_MS plus 30 seconds after
;; it started halts the JVM (exit 124), so the JVM never outlives a parent
;; that stopped waiting. End of input ends the driver.
(ns anomaly.elle-batch
  (:require [clojure.data.json :as json]
            [clojure.string :as str]
            [clojure.set :as set]
            [clojure.tools.cli :as tcli]
            [elle.txn :as ct]
            [jepsen.history :as h]
            [elle_cli.cli :as cli]))

(def proto
  (java.io.PrintStream. (java.io.FileOutputStream. java.io.FileDescriptor/out) true "UTF-8"))

(defn send! [m]
  (locking proto
    (.println proto (json/write-str m))
    (.flush proto)))

(def current (atom nil))

(defn watchdog []
  (doto (Thread.
          (fn []
            (loop []
              (Thread/sleep 1000)
              (when-let [{:keys [id until]} @current]
                (when (> (System/currentTimeMillis) until)
                  (binding [*out* *err*]
                    (println "elle-batch: request" id "exceeded its deadline; halting"))
                  (.halt (Runtime/getRuntime) 124)))
              (recur))))
    (.setDaemon true)
    (.start)))

(defn names [xs]
  (vec (sort (map name xs))))

(defn per-model [options analysis models]
  (let [found (set (keys (:anomalies analysis)))]
    (into {}
          (for [m models]
            (let [o   (assoc options :consistency-models [(keyword m)])
                  bad (set/intersection found (ct/prohibited-anomaly-types o))
                  rep (set/intersection found (ct/reportable-anomaly-types o))]
              [m {:valid         (cond (seq bad) "false" (seq rep) "unknown" :else "true")
                  :anomaly_types (names rep)}])))))

(defn analyse [args models]
  (let [{:keys [options arguments errors]} (tcli/parse-opts args cli/opts)]
    (when (seq errors)
      (throw (ex-info (str/join "; " errors) {})))
    (when-not (= 1 (count arguments))
      (throw (ex-info "expected exactly one history file" {})))
    (let [path   (first arguments)
          reader (or (:format options) (cli/read-fn-by-extension path))
          _      (when-not reader
                   (throw (ex-info (str "no reader for " path) {})))
          t0     (System/nanoTime)
          hist   (h/history (reader path))
          a      (cli/check-history (:model options) hist options)
          v      (:valid? a)]
      (cond-> {:valid         (if (keyword? v) (name v) (str v))
               :anomaly_types (names (:anomaly-types a))
               :not           (names (:not a))
               :also_not      (names (:also-not a))
               :ms            (/ (- (System/nanoTime) t0) 1e6)}
        (seq models) (assoc :models (per-model options a models))))))

(defn -main []
  (System/setOut System/err)
  (watchdog)
  (send! {:ready true})
  (binding [*out* *err*]
    (loop []
      (when-let [line (read-line)]
        (when-not (str/blank? line)
          (let [req  (json/read-str line :key-fn keyword)
                id   (:id req)
                ms   (long (or (:deadline_ms req) 600000))]
            (reset! current {:id id :until (+ (System/currentTimeMillis) ms 30000)})
            (send! (try (assoc (analyse (:args req) (:models req)) :id id)
                        (catch Throwable t
                          {:id id :error (str (.getName (class t)) ": " (.getMessage t))})))
            (reset! current nil)))
        (recur)))))

(-main)
