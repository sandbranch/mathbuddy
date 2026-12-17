# mathbuddy helper for R Jupyter kernels (IRkernel), built into mathbuddy.
#
# mathbuddy defines this once, silently, in the kernel it attaches to. IRkernel
# ignores user_expressions, so mathbuddy calls these with cat() in an execution
# that keeps no history and reads the printed text back; frontends such as
# jotter only show output of executions they started themselves.
#
# Everything lives in one hidden object, .mathbuddy (ls() does not list it).
# Listing and inspection match the RStudio bridge (bridge.R), so the model
# sees the same format in both.
.mathbuddy <- local({
  clip <- function(s, n = 2000L) {
    s <- paste(s, collapse = "\n")
    if (nchar(s) > n) paste0(substr(s, 1L, n %/% 2L), "\n...(truncated)...\n", substr(s, nchar(s) - n %/% 2L, nchar(s))) else s
  }

  describe_var <- function(n, v) {
    d <- dim(v)
    extra <- if (!is.null(d)) paste0(" dim=", paste(d, collapse = "x"))
             else if (is.atomic(v) || is.list(v)) paste0(" length=", length(v)) else ""
    if (is.data.frame(v)) extra <- paste0(extra, " cols=", clip(paste(names(v), collapse = ","), 200L))
    paste0(n, ": ", paste(class(v), collapse = "/"), extra)
  }
  vars <- function() {
    nms <- ls(globalenv())
    if (!length(nms)) return("(no variables in the global environment)")
    paste(vapply(nms, function(n) describe_var(n, get(n, envir = globalenv())), ""), collapse = "\n")
  }

  # Only names, $, [[ ]] and [ ] with constants: looking must not change anything.
  safe_expr <- function(e) {
    if (is.name(e) || (is.atomic(e) && length(e) == 1L)) return(TRUE)
    if (is.call(e)) {
      f <- e[[1L]]
      if (is.name(f) && as.character(f) %in% c("$", "[[", "[", "@")) {
        return(all(vapply(as.list(e)[-1L], function(a) identical(a, quote(expr = )) || safe_expr(a), TRUE)))
      }
      if (is.name(f) && as.character(f) == ":" && all(vapply(as.list(e)[-1L], function(a) is.atomic(a), TRUE))) return(TRUE)
    }
    FALSE
  }
  inspect <- function(txt) {
    e <- tryCatch(parse(text = txt, keep.source = FALSE), error = function(err) NULL)
    if (is.null(e) || length(e) != 1L || !safe_expr(e[[1L]])) {
      return("refused: only names, $, [[ ]] and [ ] with constants can be inspected (no function calls)")
    }
    v <- tryCatch(eval(e[[1L]], globalenv()), error = function(err) structure(conditionMessage(err), class = "mb_err"))
    if (inherits(v, "mb_err")) return(paste("Error:", unclass(v)))
    out <- c(paste0(txt, ": ", paste(class(v), collapse = "/")))
    if (is.function(v)) {
      out <- c(out, utils::capture.output(print(args(v))))
    } else {
      out <- c(out, utils::capture.output(utils::str(v, max.level = 1L, list.len = 25L, vec.len = 4L)))
      if (is.data.frame(v)) {
        out <- c(out, "head:", utils::capture.output(print(utils::head(v, 8L))))
        out <- c(out, "summary:", utils::capture.output(print(summary(v))))
      } else if (is.numeric(v) && length(v) > 1L) {
        out <- c(out, "summary:", utils::capture.output(print(summary(v))))
      }
    }
    clip(out, 2500L)
  }

  # The helper packages that are installed, as the bridge reports them, each
  # marked "(loaded)" when it is attached, so the model knows what needs library().
  packages <- function() {
    have <- Filter(function(p) requireNamespace(p, quietly = TRUE), c("ggplot2", "dplyr", "tidyr", "data.table"))
    attached <- sub("^package:", "", grep("^package:", search(), value = TRUE))
    paste(vapply(have, function(p) if (p %in% attached) paste(p, "(loaded)") else p, ""), collapse = "\n")
  }

  environment()
})
