#pragma once
#include "cangjie/AST/Walker.h"
#include "cangjie/AST/Types.h"
#include "cangjie/Basic/Print.h"
#include <sstream>
#include <unordered_map>

// Included by the pinned cjc frontend after semantic resolution. Emit only
// compiler positions and numeric type kinds, never JSON built from user text.
namespace Cangjie::TriAICalls {
using namespace AST;

inline void Emit(const File& file)
{
    std::ostringstream out;
    out << "\"triaiCalls\":{\"format\":\"triai-cjc-calls/1\",\"nodes\":[";
    bool first = true;
    auto begin = [&](unsigned kind) {
        if (!first) {
            out << ',';
        }
        first = false;
        out << '[' << kind;
    };
    auto point = [&](const Position& pos) {
        out << ",[" << pos.fileID << ',' << pos.line << ',' << pos.column << ']';
    };
    auto local = [&](const Node& n) {
        return n.curFile == &file && !n.curMacroCall && !n.TestAttr(Attribute::COMPILER_ADD)
            && Ty::IsTyCorrect(n.ty);
    };
    auto supported = [&](const FuncDecl& f) {
        if (!local(f) || f.outerDecl || !f.funcBody || !f.funcBody->body || f.funcBody->generic
            || f.funcBody->outerFunc || f.funcBody->paramLists.size() != 1
            || !f.funcBody->paramLists.front() || f.hasVariableLenArg || f.ownerFunc) {
            return false;
        }
        const auto& params = f.funcBody->paramLists.front()->params;
        for (const auto& param : params) {
            if (!param || !local(*param) || !param->ty->IsPrimitive()) {
                return false;
            }
        }
        return params.size() <= 4096;
    };
    ConstWalker functions(&file, [&](Ptr<const Node> node) {
        if (node->curMacroCall || node->TestAttr(Attribute::COMPILER_ADD)) {
            return VisitAction::SKIP_CHILDREN;
        }
        if (node->astKind != ASTKind::FUNC_DECL) {
            return VisitAction::WALK_CHILDREN;
        }
        const auto& owner = static_cast<const FuncDecl&>(*node);
        if (!supported(owner)) {
            return VisitAction::SKIP_CHILDREN;
        }
        begin(1);
        point(owner.begin);
        point(owner.end);
        point(owner.identifier.Begin());
        point(owner.identifier.End());
        for (const auto& param : owner.funcBody->paramLists.front()->params) {
            point(param->identifier.Begin());
            point(param->identifier.End());
            out << ',' << static_cast<unsigned>(param->ty->kind);
        }
        out << ']';
        ConstWalker body(&*owner.funcBody->body, [&](Ptr<const Node> child) {
            if (child->curMacroCall || child->TestAttr(Attribute::COMPILER_ADD)
                || child->astKind == ASTKind::FUNC_DECL || child->astKind == ASTKind::LAMBDA_EXPR) {
                return VisitAction::SKIP_CHILDREN;
            }
            if (child->astKind != ASTKind::CALL_EXPR || !local(*child)) {
                return VisitAction::WALK_CHILDREN;
            }
            const auto& call = static_cast<const CallExpr&>(*child);
            if (!call.baseFunc || call.baseFunc->astKind != ASTKind::REF_EXPR
                || !local(*call.baseFunc) || !call.resolvedFunction || !supported(*call.resolvedFunction)
                || call.args.size() > 4096) {
                return VisitAction::WALK_CHILDREN;
            }
            const auto& ref = static_cast<const RefExpr&>(*call.baseFunc);
            const auto& target = *call.resolvedFunction;
            if (!ref.ref.target || &*ref.ref.target != &target) {
                return VisitAction::WALK_CHILDREN;
            }
            begin(2);
            point(call.begin);
            point(call.end);
            point(owner.identifier.Begin());
            point(target.identifier.Begin());
            point(ref.ref.identifier.Begin());
            point(ref.ref.identifier.End());
            out << ',' << call.args.size();
            const auto& params = target.funcBody->paramLists.front()->params;
            bool complete = call.defaultArgs.empty() && params.size() == call.args.size()
                && (!call.desugarArgs || call.desugarArgs->size() == params.size());
            std::unordered_map<const FuncArg*, size_t> written;
            for (size_t i = 0; complete && i < call.args.size(); ++i) {
                complete = call.args[i] && written.emplace(&*call.args[i], i).second;
            }
            std::ostringstream actuals;
            for (size_t i = 0; complete && i < params.size(); ++i) {
                const FuncArg* arg = nullptr;
                if (call.desugarArgs) {
                    if ((*call.desugarArgs)[i]) {
                        arg = &*(*call.desugarArgs)[i];
                    }
                } else {
                    arg = &*call.args[i];
                }
                auto it = written.find(arg);
                if (it == written.end() || arg->withInout || !arg->expr || !local(*arg->expr)
                    || !arg->expr->ty->IsPrimitive() || arg->expr->ty->kind != params[i]->ty->kind) {
                    complete = false;
                    break;
                }
                const auto& a = arg->expr->begin;
                const auto& b = arg->expr->end;
                actuals << ",[" << a.fileID << ',' << a.line << ',' << a.column << "],["
                        << b.fileID << ',' << b.line << ',' << b.column << "],"
                        << static_cast<unsigned>(arg->expr->ty->kind) << ',' << it->second;
                written.erase(it);
            }
            if (complete) {
                out << ",1" << actuals.str();
            } else {
                out << ",0";
            }
            out << ']';
            return VisitAction::WALK_CHILDREN;
        });
        body.Walk();
        return VisitAction::SKIP_CHILDREN;
    });
    functions.Walk();
    out << "]},";
    PrintNoSplit(out.str());
}
} // namespace Cangjie::TriAICalls
