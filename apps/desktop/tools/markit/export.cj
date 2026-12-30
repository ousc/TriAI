package triai_markit
import markit.Markit
import codehl.languages.registerGrammar
import codehl.themes.registerTheme
import markit.bundles.GFMBundle
import markit.plugins.gfm.block.math_block.MathBlockConfig
import markit.plugins.gfm.inline.inline_math.InlineMathConfig
import markit.plugins.standard.block.fenced_code_block.FencedCodeBlockConfig

@JSExport
public func render(text: String): String {
    return Markit(GFMBundle(
        fencedCodeBlockConfig: FencedCodeBlockConfig(enableCodehl: true, enableMermaid: true),
        inlineMathConfig: InlineMathConfig(enableHtmlMathtex: true),
        mathBlockConfig: MathBlockConfig(enableHtmlMathtex: true)
    )).renderHtml(text)
}

@JSExport
public func installAsset(ids: String, scope: String, body: String): Unit {
    if (scope.isEmpty()) { registerTheme(ids, body) }
    else { registerGrammar(ids, scope, body) }
}
