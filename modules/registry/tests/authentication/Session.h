#import <AuthenticationServices/AuthenticationServices.h>

NS_ASSUME_NONNULL_BEGIN
@interface FixtureSession : NSObject
@property(nonatomic, weak) id presentationContextProvider;
- (instancetype)initWithURL:(NSURL *)url callbackURLScheme:(NSString *)scheme
          completionHandler:(ASWebAuthenticationSessionCompletionHandler)completionHandler;
- (BOOL)start;
- (void)cancel;
@end

NS_ASSUME_NONNULL_END
